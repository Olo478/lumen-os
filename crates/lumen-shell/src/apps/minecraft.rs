//! Лаунчер Minecraft (Java Edition, offline-режим):
//! - путь к Java (по умолчанию JRE из образа), проверка версии Java;
//! - каталог игры, имя игрока, выбор версии из .minecraft/versions;
//! - сборка classpath по version.json, нативы (natives-linux), запуск Java.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use lumen_ui::{Canvas, Rect};
use serde_json::Value;

use crate::fonts::Fonts;
use crate::keys::*;
use crate::theme::*;
use crate::ui;

pub const DEFAULT_JAVA: &str = "/usr/lib/jvm/java-17-openjdk/bin/java";
pub const DEFAULT_GAME_DIR: &str = "/home/user/.minecraft";
const LOG_FILE: &str = "/tmp/lumen-mc.log";

#[derive(Clone, Copy, PartialEq)]
pub enum McField {
    None,
    Java,
    Dir,
    User,
}

#[derive(Clone)]
pub struct McVersion {
    pub id: String,
    pub json: PathBuf,
}

pub struct McApp {
    pub java_path: String,
    pub game_dir: String,
    pub username: String,
    pub focus: McField,
    pub versions: Vec<McVersion>,
    pub sel: usize,
    pub log: Vec<String>,
    pub child: Option<Child>,
    pub status: String,
    pub java_info: String,
}

// ---- геометрия ----
fn java_field(area: Rect) -> Rect {
    Rect::new(area.x + 24, area.y + 40, area.w - 48 - 136, 38)
}
fn java_btn(area: Rect) -> Rect {
    Rect::new(area.x + area.w - 24 - 126, area.y + 40, 126, 38)
}
fn user_field(area: Rect) -> Rect {
    Rect::new(area.x + 24, area.y + 154, 220, 38)
}
fn ver_sel(area: Rect) -> Rect {
    Rect::new(area.x + 260, area.y + 154, 280, 38)
}
fn ver_prev(area: Rect) -> Rect {
    Rect::new(ver_sel(area).x, ver_sel(area).y, 32, 38)
}
fn ver_next(area: Rect) -> Rect {
    let s = ver_sel(area);
    Rect::new(s.right() - 32, s.y, 32, 38)
}
fn dir_field(area: Rect) -> Rect {
    Rect::new(area.x + 24, area.y + 224, area.w - 48, 38)
}
fn play_btn(area: Rect) -> Rect {
    Rect::new(area.x + 24, area.y + 284, 170, 46)
}
fn log_panel(area: Rect) -> Rect {
    Rect::new(area.x + 24, area.y + 350, area.w - 48, (area.h - 350 - 24).max(60))
}

fn scan_versions(game_dir: &str) -> Vec<McVersion> {
    let mut out = Vec::new();
    let vdir = Path::new(game_dir).join("versions");
    if let Ok(rd) = fs::read_dir(&vdir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                    let json = p.join(format!("{}.json", name));
                    if json.exists() {
                        out.push(McVersion {
                            id: name.to_string(),
                            json,
                        });
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

fn lib_allowed(lib: &Value) -> bool {
    let rules = match lib.get("rules").and_then(|r| r.as_array()) {
        Some(r) => r,
        None => return true,
    };
    let mut allowed = false;
    for rule in rules {
        let action = rule.get("action").and_then(|a| a.as_str()).unwrap_or("allow");
        let os_ok = match rule.get("os") {
            None => true,
            Some(os) => os.get("name").and_then(|n| n.as_str()).unwrap_or("") == "linux",
        };
        // правила с features (доп. разрешение экрана и т.п.) пропускаем
        let feat_ok = rule.get("features").is_none();
        if os_ok && feat_ok {
            allowed = action == "allow";
        }
    }
    allowed
}

fn maven_rel(name: &str) -> Option<String> {
    let parts: Vec<&str> = name.split(':').collect();
    if parts.len() < 3 {
        return None;
    }
    let (group, artifact, version) = (parts[0], parts[1], parts[2]);
    let mut rel = group.replace('.', "/");
    rel.push('/');
    rel.push_str(artifact);
    rel.push('/');
    rel.push_str(version);
    rel.push('/');
    rel.push_str(artifact);
    rel.push('-');
    rel.push_str(version);
    if parts.len() > 3 {
        rel.push('-');
        rel.push_str(parts[3]);
    }
    rel.push_str(".jar");
    Some(rel)
}

fn extract_natives(jar: &Path, out: &Path) {
    if let Ok(file) = File::open(jar) {
        if let Ok(mut zip) = zip::ZipArchive::new(file) {
            for i in 0..zip.len() {
                if let Ok(mut entry) = zip.by_index(i) {
                    let name = entry.name().to_string();
                    if name.ends_with(".so") && !entry.is_dir() {
                        if let Some(base) = Path::new(&name).file_name() {
                            let dest = out.join(base);
                            let mut buf = Vec::new();
                            if entry.read_to_end(&mut buf).is_ok() {
                                let _ = fs::write(&dest, &buf);
                            }
                        }
                    }
                }
            }
        }
    }
}

impl McApp {
    pub fn new() -> McApp {
        let java_path = if Path::new(DEFAULT_JAVA).exists() {
            DEFAULT_JAVA.to_string()
        } else if Path::new("/usr/bin/java").exists() {
            "/usr/bin/java".to_string()
        } else {
            DEFAULT_JAVA.to_string()
        };
        let game_dir = DEFAULT_GAME_DIR.to_string();
        let versions = scan_versions(&game_dir);
        let mut log = vec![
            "Lumen Minecraft Launcher готов.".to_string(),
            format!("Java по умолчанию: {}", java_path),
            format!("Найдено версий в {}: {}", game_dir, versions.len()),
        ];
        if versions.is_empty() {
            log.push("Добавьте версию в .minecraft/versions/<id>/<id>.json".to_string());
        }
        McApp {
            java_path,
            game_dir,
            username: "Player".to_string(),
            focus: McField::None,
            versions,
            sel: 0,
            log,
            child: None,
            status: "Готов к запуску".to_string(),
            java_info: String::new(),
        }
    }

    fn push_log(&mut self, line: &str) {
        let mut t = line.trim().to_string();
        if t.chars().count() > 150 {
            t = t.chars().take(149).collect::<String>() + "…";
        }
        if !t.is_empty() {
            self.log.push(t);
        }
        if self.log.len() > 120 {
            let drop = self.log.len() - 120;
            self.log.drain(0..drop);
        }
    }

    fn rescan(&mut self) {
        self.versions = scan_versions(&self.game_dir);
        if self.sel >= self.versions.len() {
            self.sel = 0;
        }
    }

    fn set_focus(&mut self, f: McField) {
        if self.focus == McField::Dir && f != McField::Dir {
            self.rescan();
        }
        self.focus = f;
    }

    fn run_java_check(&mut self) {
        let java = self.java_path.trim().to_string();
        if java.is_empty() {
            self.java_info = "Путь к Java не указан".to_string();
            self.status = "Укажите путь к Java".to_string();
            return;
        }
        self.push_log(&format!("$ {} -version", java));
        match Command::new(&java).arg("-version").output() {
            Ok(out) => {
                let mut text = String::new();
                text.push_str(&String::from_utf8_lossy(&out.stderr));
                text.push_str(&String::from_utf8_lossy(&out.stdout));
                let first = text
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if out.status.success() && !first.is_empty() {
                    self.java_info = first.clone();
                    self.status = "Java работает".to_string();
                    for l in text.lines().take(3) {
                        self.push_log(l.trim());
                    }
                } else {
                    self.java_info = "Java не ответила корректно".to_string();
                    self.status = "Ошибка Java".to_string();
                    self.push_log(&format!("Код выхода: {:?}", out.status.code()));
                }
            }
            Err(e) => {
                self.java_info = "Java не найдена по указанному пути".to_string();
                self.status = "Java не найдена".to_string();
                self.push_log(&format!("Ошибка запуска Java: {}", e));
            }
        }
    }

    fn play(&mut self) {
        if self.child.is_some() {
            self.push_log("Процесс уже запущен.");
            return;
        }
        match self.launch() {
            Ok(()) => {}
            Err(msg) => {
                self.status = "Ошибка запуска".to_string();
                self.push_log(&format!("Ошибка: {}", msg));
            }
        }
    }

    fn launch(&mut self) -> Result<(), String> {
        let v = self
            .versions
            .get(self.sel)
            .cloned()
            .ok_or_else(|| "Версия не выбрана: добавьте .minecraft/versions/<id>/<id>.json".to_string())?;
        let java = self.java_path.trim().to_string();
        if java.is_empty() {
            return Err("Не указан путь к Java".to_string());
        }
        let game_dir = self.game_dir.trim().to_string();
        let json_text = fs::read_to_string(&v.json)
            .map_err(|e| format!("Не читается {}: {}", v.json.display(), e))?;
        let json: Value =
            serde_json::from_str(&json_text).map_err(|e| format!("Ошибка JSON версии: {}", e))?;
        let id = json
            .get("id")
            .and_then(|x| x.as_str())
            .unwrap_or(&v.id)
            .to_string();
        let main_class = json
            .get("mainClass")
            .and_then(|x| x.as_str())
            .ok_or_else(|| "В JSON версии нет mainClass".to_string())?
            .to_string();
        let vdir = v
            .json
            .parent()
            .ok_or_else(|| "Нет каталога версии".to_string())?
            .to_path_buf();
        let jar = vdir.join(format!("{}.jar", id));
        if !jar.exists() {
            return Err(format!("Не найден {} — добавьте файлы версии", jar.display()));
        }
        let libs_dir = Path::new(&game_dir).join("libraries");
        let mut cp: Vec<String> = vec![jar.to_string_lossy().to_string()];
        let mut native_jars: Vec<PathBuf> = Vec::new();
        if let Some(libs) = json.get("libraries").and_then(|x| x.as_array()) {
            for lib in libs {
                if !lib_allowed(lib) {
                    continue;
                }
                let name = match lib.get("name").and_then(|x| x.as_str()) {
                    Some(n) => n,
                    None => continue,
                };
                if let Some(rel) = maven_rel(name) {
                    let p = libs_dir.join(rel);
                    if p.exists() {
                        cp.push(p.to_string_lossy().to_string());
                    }
                }
                if let Some(nat) = lib
                    .get("natives")
                    .and_then(|n| n.get("linux"))
                    .and_then(|s| s.as_str())
                {
                    let cls = nat.replace("${arch}", "64");
                    let parts: Vec<&str> = name.split(':').collect();
                    if parts.len() >= 3 {
                        let rel = format!(
                            "{}/{}/{}/{}-{}-{}.jar",
                            parts[0].replace('.', "/"),
                            parts[1],
                            parts[2],
                            parts[1],
                            parts[2],
                            cls
                        );
                        let p2 = libs_dir.join(rel);
                        if p2.exists() {
                            cp.push(p2.to_string_lossy().to_string());
                            native_jars.push(p2);
                        }
                    }
                }
            }
        }
        let natives_dir = vdir.join("natives");
        if !native_jars.is_empty() {
            let _ = fs::create_dir_all(&natives_dir);
            for nj in &native_jars {
                extract_natives(nj, &natives_dir);
            }
        }

        let mut args: Vec<String> = vec!["-Xms128M".to_string(), "-Xmx512M".to_string()];
        if !native_jars.is_empty() {
            args.push(format!("-Djava.library.path={}", natives_dir.display()));
        }
        args.push("-cp".to_string());
        args.push(cp.join(":"));
        args.push(main_class.clone());

        let assets_dir = Path::new(&game_dir).join("assets");
        let assets_str = assets_dir.to_string_lossy().to_string();
        let username = if self.username.trim().is_empty() {
            "Player"
        } else {
            self.username.trim()
        };
        let asset_index = json
            .get("assetIndex")
            .and_then(|a| a.get("id"))
            .and_then(|s| s.as_str())
            .unwrap_or("legacy");
        let uuid = "00000000000030008000000000000000";

        // Подстановки, используемые в аргументах версий Minecraft
        let subst = |s: &str| -> String {
            s.replace("${auth_player_name}", username)
                .replace("${version_name}", &id)
                .replace("${game_directory}", &game_dir)
                .replace("${assets_root}", &assets_str)
                .replace("${assets_index_name}", asset_index)
                .replace("${auth_uuid}", uuid)
                .replace("${auth_access_token}", "0")
                .replace("${user_type}", "legacy")
                .replace("${version_type}", "release")
                .replace("${resolution_width}", "854")
                .replace("${resolution_height}", "480")
        };

        args.push("--username".to_string());
        args.push(username.to_string());
        args.push("--version".to_string());
        args.push(id.clone());
        args.push("--gameDir".to_string());
        args.push(game_dir.clone());
        args.push("--assetsDir".to_string());
        args.push(assets_str.clone());
        args.push("--assetIndex".to_string());
        args.push(asset_index.to_string());
        args.push("--uuid".to_string());
        args.push(uuid.to_string());
        args.push("--accessToken".to_string());
        args.push("0".to_string());
        args.push("--userType".to_string());
        args.push("legacy".to_string());
        args.push("--versionType".to_string());
        args.push("release".to_string());

        if let Some(extra) = json
            .get("arguments")
            .and_then(|a| a.get("game"))
            .and_then(|g| g.as_array())
        {
            for a in extra {
                if let Some(s) = a.as_str() {
                    args.push(subst(s));
                }
            }
        } else if let Some(ma) = json.get("minecraftArguments").and_then(|s| s.as_str()) {
            for tok in ma.split_whitespace() {
                args.push(subst(tok));
            }
        }

        let logf = File::create(LOG_FILE).map_err(|e| format!("Не удалось создать лог: {}", e))?;
        let logf2 = logf
            .try_clone()
            .map_err(|e| format!("Не удалось создать лог: {}", e))?;
        let mut cmd = Command::new(&java);
        cmd.args(&args)
            .current_dir(&game_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::from(logf))
            .stderr(Stdio::from(logf2));
        match cmd.spawn() {
            Ok(child) => {
                let pid = child.id();
                self.child = Some(child);
                self.status = format!("Запущено (PID {})", pid);
                self.push_log(&format!(
                    "Запуск «{}»: {} -cp <{} элементов> {}",
                    id,
                    java,
                    cp.len(),
                    main_class
                ));
                self.push_log(&format!("Java-процесс запущен, PID {}", pid));
                Ok(())
            }
            Err(e) => Err(format!("Не удалось запустить Java: {}", e)),
        }
    }

    /// Проверка завершения Java-процесса (вызывается из главного цикла).
    pub fn poll(&mut self) -> bool {
        let mut finished = None;
        if let Some(child) = self.child.as_mut() {
            if let Ok(Some(st)) = child.try_wait() {
                finished = Some(st);
            }
        }
        if let Some(st) = finished {
            self.child = None;
            self.status = "Процесс завершён".to_string();
            self.push_log(&format!("Процесс завершён: {}", st));
            if let Ok(text) = fs::read_to_string(LOG_FILE) {
                let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
                let start = lines.len().saturating_sub(14);
                for l in &lines[start..] {
                    self.push_log(l);
                }
            }
            return true;
        }
        false
    }

    pub fn title(&self) -> String {
        "Minecraft Launcher".to_string()
    }

    pub fn draw(&mut self, c: &mut Canvas, fonts: &Fonts, area: Rect, mouse: Option<(i32, i32)>) {
        if area.w < 420 || area.h < 420 {
            return;
        }
        let hov = |r: Rect| matches!(mouse, Some((mx, my)) if r.contains(mx, my));

        // --- Java ---
        fonts.f13b.draw(c, area.x + 24, area.y + 16, "JAVA", TEXT_MUTE);
        ui::input_field(
            c,
            fonts,
            java_field(area),
            &self.java_path,
            self.focus == McField::Java,
            true,
            "Путь к исполняемому файлу java",
        );
        let jb = java_btn(area);
        ui::button(c, &fonts.f13b, jb, "Проверить", ui::Btn::Ghost, hov(jb), true);
        let info = if self.java_info.is_empty() {
            "Нажмите «Проверить», чтобы узнать версию Java".to_string()
        } else {
            self.java_info.clone()
        };
        let info_color = if self.java_info.is_empty() {
            TEXT_MUTE
        } else if self.java_info.to_lowercase().contains("version") {
            MINT
        } else {
            AMBER
        };
        let info_clip = Rect::new(area.x + 24, area.y + 82, area.w - 48, 22);
        let shown = ui::fit_text(&fonts.f13, &info, info_clip.w);
        fonts.f13.draw_clip(c, info_clip.x, info_clip.y, &shown, info_color, Some(info_clip));

        // --- Игра ---
        fonts.f13b.draw(c, area.x + 24, area.y + 112, "ИГРА", TEXT_MUTE);
        fonts.f13.draw(c, area.x + 24, area.y + 134, "Имя игрока", TEXT_MUTE);
        fonts.f13.draw(c, area.x + 260, area.y + 134, "Версия", TEXT_MUTE);
        ui::input_field(
            c,
            fonts,
            user_field(area),
            &self.username,
            self.focus == McField::User,
            true,
            "Player",
        );

        let vs = ver_sel(area);
        c.round_rect(vs, 10.0, FIELD);
        c.round_rect_stroke(vs, 10.0, BORDER, 1.0);
        let vp = ver_prev(area);
        let vn = ver_next(area);
        let vp_h = hov(vp);
        let vn_h = hov(vn);
        if vp_h {
            c.round_rect(Rect::new(vp.x + 2, vp.y + 2, vp.w - 4, vp.h - 4), 8.0, SURFACE_2);
        }
        if vn_h {
            c.round_rect(Rect::new(vn.x + 2, vn.y + 2, vn.w - 4, vn.h - 4), 8.0, SURFACE_2);
        }
        let arrow_y = vs.y + (vs.h - fonts.f13.line_height) / 2;
        fonts.f13b.draw_centered(c, vp, arrow_y, "◀", if vp_h { TEXT } else { TEXT_DIM });
        fonts.f13b.draw_centered(c, vn, arrow_y, "▶", if vn_h { TEXT } else { TEXT_DIM });
        let vtext = if self.versions.is_empty() {
            "Нет версий".to_string()
        } else {
            self.versions[self.sel].id.clone()
        };
        let vclip = Rect::new(vs.x + 34, vs.y, vs.w - 68, vs.h);
        let vshown = ui::fit_text(&fonts.f15b, &vtext, vclip.w);
        let vy = vs.y + (vs.h - fonts.f15b.line_height) / 2;
        fonts.f15b.draw_centered(
            c,
            vclip,
            vy,
            &vshown,
            if self.versions.is_empty() { TEXT_MUTE } else { TEXT },
        );

        let hint_x = vs.right() + 14;
        let hint_clip = Rect::new(hint_x, area.y + 154, area.right() - 24 - hint_x, 38);
        if hint_clip.w > 40 {
            let hint = if self.versions.is_empty() {
                "Добавьте версию в .minecraft/versions".to_string()
            } else {
                format!("Найдено: {}", self.versions.len())
            };
            let shown = ui::fit_text(&fonts.f13, &hint, hint_clip.w);
            fonts.f13.draw_clip(
                c,
                hint_clip.x,
                area.y + 154 + (38 - fonts.f13.line_height) / 2,
                &shown,
                if self.versions.is_empty() { AMBER } else { TEXT_MUTE },
                Some(hint_clip),
            );
        }

        fonts.f13.draw(c, area.x + 24, area.y + 206, "Каталог игры", TEXT_MUTE);
        ui::input_field(
            c,
            fonts,
            dir_field(area),
            &self.game_dir,
            self.focus == McField::Dir,
            true,
            "/home/user/.minecraft",
        );

        // --- Запуск ---
        let pb = play_btn(area);
        let can_play = !self.versions.is_empty() && self.child.is_none();
        ui::button(c, &fonts.f15b, pb, "Играть", ui::Btn::Primary, hov(pb), can_play);
        let status = if self.child.is_some() {
            format!("{}  •", self.status)
        } else {
            self.status.clone()
        };
        let sclip = Rect::new(pb.right() + 16, pb.y, area.right() - 24 - (pb.right() + 16), pb.h);
        let status_shown = ui::fit_text(&fonts.f15, &status, sclip.w);
        fonts.f15.draw_clip(
            c,
            sclip.x,
            pb.y + (pb.h - fonts.f15.line_height) / 2,
            &status_shown,
            if self.child.is_some() { MINT } else { TEXT_DIM },
            Some(sclip),
        );

        // --- Журнал ---
        let lp = log_panel(area);
        c.round_rect(lp, 12.0, PANEL_DARK);
        c.round_rect_stroke(lp, 12.0, BORDER_SOFT, 1.0);
        fonts.f13b.draw_clip(
            c,
            lp.x + 16,
            lp.y + 12,
            "ЖУРНАЛ",
            TEXT_MUTE,
            Some(Rect::new(lp.x + 12, lp.y + 4, lp.w - 24, 24)),
        );
        let line_h = fonts.f13.line_height + 2;
        let start_y = lp.y + 34;
        let max_lines = ((lp.bottom() - 8 - start_y) / line_h).max(1) as usize;
        let n = self.log.len();
        let first = n.saturating_sub(max_lines);
        for (i, line) in self.log[first..].iter().enumerate() {
            let y = start_y + i as i32 * line_h;
            let clip = Rect::new(lp.x + 6, start_y - 2, lp.w - 12, lp.h - 34);
            let shown = ui::fit_text(&fonts.f13, line, clip.w - 24);
            // выделяем строки «Ошибка» янтарным
            let color = if line.starts_with("Ошибка") || line.starts_with("Процесс") {
                AMBER
            } else {
                TEXT_DIM
            };
            fonts.f13.draw_clip(c, lp.x + 16, y, &shown, color, Some(clip));
        }
    }

    pub fn on_click(&mut self, x: i32, y: i32, area: Rect, _fonts: &Fonts) {
        if java_btn(area).contains(x, y) {
            self.run_java_check();
            return;
        }
        if play_btn(area).contains(x, y) {
            if !self.versions.is_empty() && self.child.is_none() {
                self.play();
            }
            return;
        }
        if ver_prev(area).contains(x, y) {
            if !self.versions.is_empty() {
                self.sel = (self.sel + self.versions.len() - 1) % self.versions.len();
            }
            return;
        }
        if ver_next(area).contains(x, y) {
            if !self.versions.is_empty() {
                self.sel = (self.sel + 1) % self.versions.len();
            }
            return;
        }
        if java_field(area).contains(x, y) {
            self.set_focus(McField::Java);
            return;
        }
        if dir_field(area).contains(x, y) {
            self.set_focus(McField::Dir);
            return;
        }
        if user_field(area).contains(x, y) {
            self.set_focus(McField::User);
            return;
        }
        self.set_focus(McField::None);
    }

    pub fn on_key(&mut self, ev: &KeyEvent, _area: Rect, _fonts: &Fonts) {
        match ev.code {
            KEY_ESC => {
                self.set_focus(McField::None);
                return;
            }
            KEY_TAB => {
                self.set_focus(match self.focus {
                    McField::Java => McField::Dir,
                    McField::Dir => McField::User,
                    _ => McField::Java,
                });
                return;
            }
            KEY_ENTER => {
                match self.focus {
                    McField::Java => self.run_java_check(),
                    McField::Dir => {
                        self.rescan();
                        self.focus = McField::None;
                    }
                    McField::User => self.play(),
                    McField::None => {}
                }
                return;
            }
            _ => {}
        }
        let field = match self.focus {
            McField::Java => Some(0),
            McField::Dir => Some(1),
            McField::User => Some(2),
            McField::None => None,
        };
        let Some(which) = field else { return };
        if ev.ctrl || ev.alt {
            return;
        }
        let target = match which {
            0 => &mut self.java_path,
            1 => &mut self.game_dir,
            _ => &mut self.username,
        };
        match ev.code {
            KEY_BACKSPACE => {
                target.pop();
            }
            _ => {
                if let Some(ch) = ev.ch {
                    if !ch.is_control() {
                        target.push(ch);
                    }
                }
            }
        }
    }
}




