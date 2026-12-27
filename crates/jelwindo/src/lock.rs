//! ext-session-lock. Güvenlik açısından kritik: `Server::lock` `Some` iken sahne yalnızca kilit
//! yüzeylerinden kurulur ve girdi yalnızca onlara gider. Kilit istemcisi ölürse kilit AÇILMAZ.

use crate::state::*;
use crate::{info, warn};
use jw_wire::{Arg, proto};

pub struct LockSurf {
    pub id: u32,
    pub obj: u32,
    pub surf: Sid,
    pub out: u32,
    sent: Vec<(u32, i32, i32)>,
    acked: Option<(i32, i32)>,
    pub mapped: bool,
}

pub struct Lock {
    pub id: u32,
    client: Cid,
    obj: u32,
    pub surfs: Vec<LockSurf>,
    /// Kilitli kare gösterilmiş çıktılar; hepsi tamamlanınca `locked` gönderilir.
    shown: Vec<u32>,
    confirmed: bool,
    /// İstemci öldü; yeni bir kilit istemcisi devralana dek siyah ekran.
    dead: bool,
}

impl Server {
    pub fn lock_manager_req(&mut self, c: Cid, op: u16, a: &mut Args) {
        if op != proto::ext_session_lock_manager_v1::req::LOCK {
            return;
        }
        let n = a.uint();
        let id = self.new_id();
        self.new_obj(c, n, &proto::ext_session_lock_v1::INTERFACE, 1, Obj::Lock(id));
        if self.lock.as_ref().is_some_and(|l| !l.dead) {
            return self.ev(c, n, proto::ext_session_lock_v1::ev::FINISHED, &[]);
        }
        info!("oturum kilitleniyor (istemci {c})");
        self.lock =
            Some(Lock { id, client: c, obj: n, surfs: Vec::new(), shown: Vec::new(), confirmed: false, dead: false });
        self.forget_unlocked();
        self.cancel_grabs();
        self.dismiss_popups();
        // Bekletilen eski (kilitsiz) kare ekranda kalmasın.
        for o in &mut self.outs {
            o.hold.clear();
        }
        self.dirty_focus = true;
        self.dirty_pointer = true;
        self.damage_all();
        self.check_locked();
    }

    /// Ekran kapalıyken ya da başka VT'deyken kilitli kare hiç gösterilemez. Geri dönüşte arka uç son kareyi, yani
    /// kilitsiz masaüstünü yeniden yakmasın.
    pub fn forget_unlocked(&mut self) {
        if (!self.active_session || !self.dpms) && self.lock.as_ref().is_some_and(|l| !l.confirmed) {
            self.backend.forget_frames();
        }
    }

    pub fn lock_req(&mut self, c: Cid, id: u32, op: u16, lid: u32, a: &mut Args) {
        use proto::ext_session_lock_v1::{error, req};
        let ours = self.lock.as_ref().is_some_and(|l| l.id == lid);
        match op {
            req::DESTROY => {
                if ours && self.lock.as_ref().is_some_and(|l| l.confirmed) {
                    self.perr(c, id, error::INVALID_DESTROY, "kilitliyken unlock_and_destroy kullanılmalı");
                }
            }
            req::UNLOCK_AND_DESTROY => {
                if !self.lock.as_ref().is_some_and(|l| l.id == lid && l.confirmed) {
                    return self.perr(c, id, error::INVALID_UNLOCK, "kilit onaylanmadan açılamaz");
                }
                info!("oturum kilidi açıldı");
                self.lock = None;
                self.dirty_focus = true;
                self.dirty_pointer = true;
                self.dirty_layout = true;
                self.damage_all();
            }
            req::GET_LOCK_SURFACE => {
                let (n, s, o) = (a.uint(), a.uint(), a.uint());
                let Some(sid) = self.surf_arg(c, s) else { return };
                let out = match self.obj(c, o).map(|o| &o.data) {
                    Some(Obj::Output(o)) => *o,
                    _ => 0,
                };
                let k = self.new_id();
                let duplicate = ours && self.lock.as_ref().is_some_and(|l| l.surfs.iter().any(|s| s.out == out));
                if duplicate {
                    return self.perr(c, id, error::DUPLICATE_OUTPUT, "çıktının kilit yüzeyi var");
                }
                if self.surfs.get(&sid).is_some_and(|s| s.buf.is_some()) {
                    return self.perr(c, id, error::ALREADY_CONSTRUCTED, "yüzeyde zaten tampon var");
                }
                if !self.set_role(sid, Role::Lock(k)) {
                    return self.perr(c, id, error::ROLE, "yüzeyin zaten rolü var");
                }
                self.new_obj(c, n, &proto::ext_session_lock_surface_v1::INTERFACE, 1, Obj::LockSurface(k));
                if let Some(l) = self.lock.as_mut().filter(|_| ours) {
                    l.surfs.push(LockSurf { id: k, obj: n, surf: sid, out, sent: Vec::new(), acked: None, mapped: false });
                    self.set_tree_output(sid, Some(out));
                    self.configure_lock(k);
                }
            }
            _ => {}
        }
    }

    fn lock_surf(&mut self, id: u32) -> Option<&mut LockSurf> {
        self.lock.as_mut()?.surfs.iter_mut().find(|s| s.id == id)
    }

    fn configure_lock(&mut self, id: u32) {
        let serial = self.next_serial();
        let Some((out, obj)) = self.lock_surf(id).map(|s| (s.out, s.obj)) else { return };
        let Some((w, h)) = self.out(out).map(|o| (o.lw, o.lh)) else { return };
        let c = self.lock.as_ref().map_or(0, |l| l.client);
        if let Some(s) = self.lock_surf(id) {
            s.sent.push((serial, w, h));
        }
        let args = [Arg::Uint(serial), Arg::Uint(w as u32), Arg::Uint(h as u32)];
        self.ev(c, obj, proto::ext_session_lock_surface_v1::ev::CONFIGURE, &args);
    }

    pub fn lock_output_changed(&mut self, out: u32) {
        let ids: Vec<u32> =
            self.lock.iter().flat_map(|l| l.surfs.iter()).filter(|s| s.out == out).map(|s| s.id).collect();
        for i in ids {
            self.configure_lock(i);
        }
    }

    pub fn lock_surface_req(&mut self, c: Cid, id: u32, op: u16, k: u32, a: &mut Args) {
        use proto::ext_session_lock_surface_v1::{error, req};
        if op != req::ACK_CONFIGURE {
            return;
        }
        let serial = a.uint();
        let Some(s) = self.lock_surf(k) else { return };
        match s.sent.iter().position(|x| x.0 == serial) {
            Some(i) => {
                s.acked = Some((s.sent[i].1, s.sent[i].2));
                s.sent.drain(..=i);
            }
            None => self.perr(c, id, error::INVALID_SERIAL, "bilinmeyen configure"),
        }
    }

    pub fn lock_pre_commit(&mut self, c: Cid, k: u32, null: bool, attaching: bool) -> bool {
        use proto::ext_session_lock_surface_v1::error;
        let Some(s) = self.lock_surf(k) else { return true };
        let (obj, acked) = (s.obj, s.acked.is_some());
        if !acked && attaching {
            self.perr(c, obj, error::COMMIT_BEFORE_FIRST_ACK, "configure onaylanmadan commit");
            return false;
        }
        if null {
            self.perr(c, obj, error::NULL_BUFFER, "kilit yüzeyi tamponsuz olamaz");
            return false;
        }
        true
    }

    pub fn lock_commit(&mut self, k: u32, has_buf: bool) {
        let c = self.lock.as_ref().map_or(0, |l| l.client);
        let Some((sid, obj, acked)) = self.lock_surf(k).map(|s| (s.surf, s.obj, s.acked)) else { return };
        let size = self.surfs.get(&sid).map(|s| s.size);
        if has_buf && size != acked {
            let e = proto::ext_session_lock_surface_v1::error::DIMENSIONS_MISMATCH;
            return self.perr(c, obj, e, &format!("boyut {size:?}, beklenen {acked:?}"));
        }
        if let Some(s) = self.lock_surf(k)
            && s.mapped != has_buf
        {
            s.mapped = has_buf;
            self.dirty_focus = true;
            self.dirty_pointer = true;
        }
    }

    /// Bu çıktı artık kilitli içeriği gösteriyor (ya da hiçbir şey göstermiyor).
    pub fn lock_shown(&mut self, out: u32) {
        if let Some(l) = &mut self.lock
            && !l.shown.contains(&out)
        {
            l.shown.push(out);
            self.check_locked();
        }
    }

    fn check_locked(&mut self) {
        let Some(l) = &mut self.lock else { return };
        if l.confirmed || l.dead || !self.outs.iter().all(|o| l.shown.contains(&o.id)) {
            return;
        }
        l.confirmed = true;
        let (c, o) = (l.client, l.obj);
        info!("oturum kilitlendi");
        self.ev(c, o, proto::ext_session_lock_v1::ev::LOCKED, &[]);
    }

    /// Kilit nesnesi `unlock` olmadan gitti: istemci çöktü ya da koparıldı.
    pub fn lock_gone(&mut self, id: u32) {
        if let Some(l) = self.lock.as_mut().filter(|l| l.id == id) {
            warn!("kilit istemcisi kilidi açmadan gitti; oturum kilitli kalıyor");
            l.dead = true;
            l.surfs.clear();
            self.dirty_focus = true;
            self.dirty_pointer = true;
            self.damage_all();
        }
    }

    pub fn lock_surface_gone(&mut self, k: u32) {
        if let Some(l) = &mut self.lock {
            l.surfs.retain(|s| s.id != k);
            self.dirty_focus = true;
            self.dirty_pointer = true;
            self.schedule_all();
        }
    }
}
