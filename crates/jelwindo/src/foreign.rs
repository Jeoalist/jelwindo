//! wlr-foreign-toplevel-management: görev çubukları için pencere listesi.

use crate::state::*;
use jw_wire::{Arg, proto};
use proto::zwlr_foreign_toplevel_handle_v1 as h;

impl Server {
    fn managers(&self) -> Vec<(Cid, u32)> {
        self.objects(|o| matches!(o, Obj::ForeignManager))
    }

    pub fn foreign_manager_bound(&mut self, c: Cid, id: u32) {
        let wins: Vec<Wid> = self.wins.values().filter(|w| w.mapped).map(|w| w.id).collect();
        for w in wins {
            self.foreign_handle(c, id, w);
        }
    }

    pub fn foreign_manager_stop(&mut self, c: Cid, id: u32) {
        self.ev(c, id, proto::zwlr_foreign_toplevel_manager_v1::ev::FINISHED, &[]);
        self.del_obj(c, id);
    }

    pub fn foreign_new(&mut self, wid: Wid) {
        for (c, m) in self.managers() {
            self.foreign_handle(c, m, wid);
        }
    }

    fn foreign_handle(&mut self, c: Cid, mgr: u32, wid: Wid) {
        let ver = self.obj(c, mgr).map_or(1, |o| o.ver);
        let n = self.server_obj(c, &h::INTERFACE, ver, Obj::Foreign(wid));
        if n == 0 {
            return;
        }
        self.ev(c, mgr, proto::zwlr_foreign_toplevel_manager_v1::ev::TOPLEVEL, &[Arg::NewId(n)]);
        let Some(w) = self.wins.get_mut(&wid) else { return };
        w.foreign.push((c, n));
        let (t, a) = (w.title.clone(), w.app_id.clone());
        self.ev(c, n, h::ev::TITLE, &[Arg::Str(Some(t))]);
        self.ev(c, n, h::ev::APP_ID, &[Arg::Str(Some(a))]);
        self.send_foreign_state(c, n, wid);
        self.send_foreign_output(c, n, wid);
        self.ev(c, n, h::ev::DONE, &[]);
    }

    fn handles(&self, wid: Wid) -> Vec<(Cid, u32)> {
        self.wins.get(&wid).map(|w| w.foreign.clone()).unwrap_or_default()
    }

    fn send_foreign_state(&mut self, c: Cid, n: u32, wid: Wid) {
        let Some(w) = self.wins.get(&wid) else { return };
        let mut st = Vec::new();
        for (on, v) in [
            (self.active == Some(wid), h::state::ACTIVATED),
            (w.fs == 1, h::state::MAXIMIZED),
            (w.fs == 2, h::state::FULLSCREEN),
        ] {
            if on {
                st.extend_from_slice(&u32::to_ne_bytes(v));
            }
        }
        self.ev(c, n, h::ev::STATE, &[Arg::Array(st)]);
    }

    fn send_foreign_output(&mut self, c: Cid, n: u32, wid: Wid) {
        let Some(out) = self.wins.get(&wid).and_then(|w| self.wss.get(&w.ws)).map(|w| w.out) else { return };
        let list = self.clients.get(&c).map(|c| c.outputs.clone()).unwrap_or_default();
        for (o, i) in list {
            let e = if i == out { h::ev::OUTPUT_ENTER } else { h::ev::OUTPUT_LEAVE };
            self.ev(c, n, e, &[Arg::Object(o)]);
        }
    }

    pub fn foreign_title(&mut self, wid: Wid) {
        let Some((t, a)) = self.wins.get(&wid).map(|w| (w.title.clone(), w.app_id.clone())) else { return };
        for (c, n) in self.handles(wid) {
            self.ev(c, n, h::ev::TITLE, &[Arg::Str(Some(t.clone()))]);
            self.ev(c, n, h::ev::APP_ID, &[Arg::Str(Some(a.clone()))]);
            self.ev(c, n, h::ev::DONE, &[]);
        }
    }

    pub fn foreign_state(&mut self, wid: Wid) {
        for (c, n) in self.handles(wid) {
            self.send_foreign_state(c, n, wid);
            self.ev(c, n, h::ev::DONE, &[]);
        }
    }

    pub fn foreign_output(&mut self, wid: Wid) {
        for (c, n) in self.handles(wid) {
            self.send_foreign_output(c, n, wid);
            self.ev(c, n, h::ev::DONE, &[]);
        }
    }

    pub fn foreign_closed(&mut self, wid: Wid) {
        for (c, n) in self.handles(wid) {
            self.ev(c, n, h::ev::CLOSED, &[]);
        }
        if let Some(w) = self.wins.get_mut(&wid) {
            w.foreign.clear();
        }
    }

    pub fn foreign_req(&mut self, _c: Cid, op: u16, wid: Wid, _a: &mut Args) {
        if !self.wins.get(&wid).is_some_and(|w| w.mapped) || self.lock.is_some() {
            return;
        }
        match op {
            h::req::ACTIVATE => self.show_window(wid),
            h::req::CLOSE => self.close_window(wid),
            h::req::SET_FULLSCREEN => self.set_fullscreen(wid, 2),
            h::req::SET_MAXIMIZED => self.set_fullscreen(wid, 1),
            h::req::UNSET_FULLSCREEN | h::req::UNSET_MAXIMIZED => self.set_fullscreen(wid, 0),
            // Küçültme yoktur.
            _ => {}
        }
    }
}
