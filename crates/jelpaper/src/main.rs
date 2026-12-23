//! jelpaper: resim ve videoları duvar kağıdı yapar. Kullanım ve tasarım: docs/jelpaper.md

mod conf;
mod daemon;
mod hyprwire;
mod ipc;
mod mpv;
mod still;
mod wl;

use std::process::ExitCode;

const HELP: &str = "\
Kullanım:
  jelpaper                                      duvar kağıdı sunucusunu başlatır
  jelpaper set YOL [--output AD] [--fit KİP]    resim ya da video koyar (KİP: cover contain fill tile)
  jelpaper pause | resume                       videoları durdurur / sürdürür
  jelpaper status                               ekranların durumu
  jelpaper current [--output AD]                görünen dosyanın yolu
  jelpaper frame ÇIKTI.png [--output AD]        ekrandaki kareyi yazar
  jelpaper frame ÇIKTI.png --file YOL [--width N]   dosyadan durağan kare çıkarır (sunucu gerekmez)
  jelpaper stop                                 sunucuyu kapatır

Ayar: ~/.config/jelpaper/config.toml (yoksa ~/.config/hypr/hyprpaper.conf okunur)";

/// Konumsal değerler ve `--ad değer` seçenekleri.
fn split(args: &[String], allowed: &[&str]) -> Result<(Vec<String>, Vec<(String, String)>), String> {
    let (mut pos, mut opts) = (Vec::new(), Vec::new());
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--" {
            pos.extend(it.by_ref().cloned());
        } else if let Some(o) = a.strip_prefix("--") {
            let (k, v) = match o.split_once('=') {
                Some((k, v)) => (k, v.to_string()),
                None => (o, it.next().ok_or_else(|| format!("--{o} değer bekler"))?.clone()),
            };
            if !allowed.contains(&k) {
                return Err(format!("bilinmeyen seçenek: --{k}"));
            }
            opts.push((k.to_string(), v));
        } else {
            pos.push(a.clone());
        }
    }
    Ok((pos, opts))
}

fn absolute(p: &str) -> Result<String, String> {
    let p = std::path::absolute(conf::expand(p)).map_err(|e| e.to_string())?;
    p.into_os_string().into_string().map_err(|_| "yol UTF-8 değil".into())
}

fn run(args: &[String]) -> Result<String, String> {
    let Some((cmd, rest)) = args.split_first() else {
        return daemon::run().map(|_| String::new());
    };
    let opt = |o: &[(String, String)], k: &str| o.iter().rev().find(|x| x.0 == k).map(|x| x.1.clone());
    let fields = match cmd.as_str() {
        "-h" | "--help" | "help" => return Ok(HELP.into()),
        "-V" | "--version" => return Ok(concat!("jelpaper ", env!("CARGO_PKG_VERSION")).into()),
        "set" => {
            let (pos, o) = split(rest, &["output", "fit"])?;
            let [path] = &pos[..] else { return Err("set tek bir dosya yolu bekler".into()) };
            let fit = opt(&o, "fit").unwrap_or_else(|| "cover".into());
            conf::Fit::parse(&fit).ok_or("fit: cover, contain, fill veya tile")?;
            vec!["set".into(), absolute(path)?, opt(&o, "output").unwrap_or_default(), fit]
        }
        "frame" => {
            let (pos, o) = split(rest, &["output", "file", "width"])?;
            let [out] = &pos[..] else { return Err("frame bir çıktı yolu bekler".into()) };
            let out = absolute(out)?;
            if let Some(f) = opt(&o, "file") {
                let width = opt(&o, "width").map_or(Ok(1920), |w| w.parse());
                let width = width.ok().filter(|w| (16..=8192).contains(w)).ok_or("--width 16..8192 arası olmalı")?;
                let png = still::extract(absolute(&f)?.as_ref(), width)?;
                std::fs::write(&out, png).map_err(|e| format!("{out}: {e}"))?;
                return Ok(String::new());
            }
            vec!["frame".into(), out, opt(&o, "output").unwrap_or_default()]
        }
        "current" => {
            let (pos, o) = split(rest, &["output"])?;
            if !pos.is_empty() {
                return Err("current yalnızca --output alır".into());
            }
            vec!["current".into(), opt(&o, "output").unwrap_or_default()]
        }
        "pause" | "resume" | "status" | "stop" if rest.is_empty() => vec![cmd.clone()],
        _ => return Err(format!("anlaşılmadı: {}\n\n{HELP}", args.join(" "))),
    };
    ipc::request(&fields).map_err(|e| format!("çalışan bir jelpaper'a ulaşılamadı: {e}"))?
}

fn main() -> ExitCode {
    let args: Result<Vec<String>, _> = std::env::args_os().skip(1).map(|a| a.into_string()).collect();
    match args.map_err(|_| "bağımsız değişken UTF-8 değil".to_string()).and_then(|a| run(&a)) {
        Ok(s) => {
            if !s.is_empty() {
                println!("{}", s.trim_end());
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("jelpaper: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options() {
        let a = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        let (p, o) = split(&a("x.png --fit=tile --output DP-1"), &["fit", "output"]).unwrap();
        assert_eq!((p.len(), o.len()), (1, 2));
        assert!(split(&a("x --foo 1"), &["fit"]).is_err());
        assert!(split(&a("x --fit"), &["fit"]).is_err());
        assert!(run(&a("set")).is_err());
    }
}
