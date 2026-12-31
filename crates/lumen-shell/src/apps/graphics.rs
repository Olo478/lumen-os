//! «Графика» — проверка системной поддержки OpenGL, EGL и Vulkan (Mesa llvmpipe + lavapipe).
//!
//! В образ встроены mesa (llvmpipe), libGL/libEGL/libGLESv2, libvulkan.so.1 и lavapipe
//! (libvulkan_lvp.so + lvp_icd.x86_64.json). Приложение запускает glxinfo и vulkaninfo
//! под Xvfb :99 и показывает производителя, рендерер, версии API и список GPU.

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use lumen_ui::{Canvas, Rect};

use crate::apps::wine;
use crate::fonts::Fonts;
use crate::keys::{KeyEvent, KEY_ENTER};
use crate::theme::*;
use crate::ui;

#[derive(Clone, Default)]
pub struct GlInfo {
    pub ok: bool,
    pub vendor: String,
    pub renderer: String,
    pub version: String,
    pub core: String,
    pub gles: String,
    pub error: String,
}

#[derive(Clone, Default)]
pub struct VkGpu {
    pub name: String,
    pub dev_type: String,
    pub api: String,
    pub driver: String,
    pub driver_info: String,
    pub driver_id: String,
}

#[derive(Clone, Default)]
pub struct VkInfo {
    pub ok: bool,
    pub loader: String,
    pub gpus: Vec<VkGpu>,
    pub error: String,
}

struct Msg {
    gl: GlInfo,
    vk: VkInfo,
}

pub struct GraphicsApp {
    checking: bool,
    rx: Option<Receiver<Msg>>,
    gl: Option<GlInfo>,
    vk: Option<VkInfo>,
    status: String,
}

fn field_after(text: &str, prefix: &str) -> String {
    text.lines()
        .find_map(|l| l.trim().strip_prefix(prefix))
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

fn parse_gl(out: &str) -> GlInfo {
    let info = GlInfo {
        ok: true,
        vendor: field_after(out, "OpenGL vendor string:"),
        renderer: field_after(out, "OpenGL renderer string:"),
        version: field_after(out, "OpenGL version string:"),
        core: field_after(out, "OpenGL core profile version string:"),
        gles: field_after(out, "OpenGL ES profile version string:"),
        error: String::new(),
    };
    if info.renderer.is_empty() && info.version.is_empty() {
        GlInfo {
            ok: false,
            error: "glxinfo не вернул строки OpenGL".to_string(),
            ..info
        }
    } else {
        info
    }
}

fn gpu_type_ru(t: &str) -> String {
    match t {
        "PHYSICAL_DEVICE_TYPE_CPU" => "ЦП (программный)".to_string(),
        "PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU" => "встроенная графика".to_string(),
        "PHYSICAL_DEVICE_TYPE_DISCRETE_GPU" => "дискретная графика".to_string(),
        "PHYSICAL_DEVICE_TYPE_VIRTUAL_GPU" => "виртуальная графика".to_string(),
        "PHYSICAL_DEVICE_TYPE_OTHER" => "другое".to_string(),
        "" => String::new(),
        other => other.to_string(),
    }
}

fn parse_vk(out: &str) -> VkInfo {
    let loader = field_after(out, "Vulkan Instance Version:");
    let mut gpus: Vec<VkGpu> = Vec::new();
    let mut cur: Option<VkGpu> = None;
    for line in out.lines() {
        let t = line.trim();
        if t.starts_with("GPU") && t.ends_with(':') {
            let num = &t[3..t.len() - 1];
            if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) {
                if let Some(g) = cur.take() {
                    gpus.push(g);
                }
                cur = Some(VkGpu::default());
                continue;
            }
        }
        if let Some(g) = cur.as_mut() {
            if let Some((k, v)) = t.split_once('=') {
                let k = k.trim();
                let v = v.trim().to_string();
                match k {
                    "apiVersion" => g.api = v,
                    "deviceType" => g.dev_type = v,
                    "deviceName" => g.name = v,
                    "driverID" => g.driver_id = v,
                    "driverName" => {
                        if g.driver.is_empty() {
                            g.driver = v;
                        }
                    }
                    "driverInfo" => g.driver_info = v,
                    _ => {}
                }
            }
        }
    }
    if let Some(g) = cur.take() {
        gpus.push(g);
    }
    if gpus.is_empty() && loader.is_empty() {
        return VkInfo {
            ok: false,
            loader,
            gpus,
            error: "vulkaninfo не вернул данные".to_string(),
        };
    }
    VkInfo { ok: true, loader, gpus, error: String::new() }
}

/// Запускает утилиту под busybox timeout с окружением программного рендерера.
fn run_tool(program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new("/bin/busybox")
        .arg("timeout")
        .arg("20")
        .arg(program)
        .args(args)
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("HOME", "/root")
        .env("DISPLAY", ":99")
        .env("XDG_RUNTIME_DIR", "/tmp")
        .env("LIBGL_ALWAYS_SOFTWARE", "1")
        .env("GALLIUM_DRIVER", "llvmpipe")
        .env("VK_ICD_FILENAMES", "/usr/share/vulkan/icd.d/lvp_icd.x86_64.json")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("запуск {}: {}", program, e))?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if out.status.success() {
        return Ok(stdout);
    }
    let mut lines: Vec<&str> = stderr.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.len() > 3 {
        lines = lines.split_off(lines.len() - 3);
    }
    let tail = lines.join(" | ");
    Err(if tail.is_empty() {
        format!("{}", out.status)
    } else {
        tail
    })
}

fn run_check() -> Msg {
    let gl = match wine::ensure_xvfb() {
        Ok(()) => match run_tool("/usr/bin/glxinfo", &["-B"]) {
            Ok(out) => parse_gl(&out),
            Err(e) => GlInfo { ok: false, error: e, ..GlInfo::default() },
        },
        Err(e) => GlInfo { ok: false, error: format!("Xvfb: {}", e), ..GlInfo::default() },
    };
    let vk = match run_tool("/usr/bin/vulkaninfo", &["--summary"]) {
        Ok(out) => parse_vk(&out),
        Err(e) => VkInfo { ok: false, error: e, ..VkInfo::default() },
    };
    crate::klog(&format!(
        "graphics: OpenGL {} ({}; {}), Vulkan {} (GPU: {})",
        if gl.ok { "ok" } else { "ошибка" },
        gl.renderer,
        gl.version,
        if vk.ok { "ok" } else { "ошибка" },
        vk.gpus.iter().map(|g| g.name.clone()).collect::<Vec<_>>().join(", ")
    ));
    Msg { gl, vk }
}

fn spawn_check() -> Receiver<Msg> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let msg = run_check();
        let _ = tx.send(msg);
    });
    rx
}

impl GraphicsApp {
    pub fn new() -> GraphicsApp {
        GraphicsApp {
            checking: true,
            rx: Some(spawn_check()),
            gl: None,
            vk: None,
            status: "Идёт проверка OpenGL и Vulkan…".to_string(),
        }
    }

    pub fn title(&self) -> String {
        "Графика".to_string()
    }

    fn start_check(&mut self) {
        if self.checking {
            return;
        }
        self.checking = true;
        self.status = "Идёт проверка OpenGL и Vulkan…".to_string();
        self.rx = Some(spawn_check());
    }

    pub fn poll(&mut self) -> bool {
        let received = self.rx.as_ref().map(|rx| rx.try_recv());
        match received {
            None => false,
            Some(Ok(msg)) => {
                let mut status = String::new();
                if msg.gl.ok {
                    status.push_str("OpenGL: ");
                    if !msg.gl.renderer.is_empty() {
                        status.push_str(&msg.gl.renderer);
                    } else {
                        status.push_str("работает");
                    }
                } else {
                    status.push_str("OpenGL: ошибка");
                }
                status.push_str(" · ");
                if msg.vk.ok {
                    status.push_str("Vulkan: ");
                    if let Some(g) = msg.vk.gpus.first() {
                        status.push_str(&g.name);
                    } else {
                        status.push_str("работает");
                    }
                } else {
                    status.push_str("Vulkan: ошибка");
                }
                self.gl = Some(msg.gl);
                self.vk = Some(msg.vk);
                self.checking = false;
                self.rx = None;
                self.status = status;
                true
            }
            Some(Err(TryRecvError::Empty)) => false,
            Some(Err(TryRecvError::Disconnected)) => {
                self.checking = false;
                self.rx = None;
                self.status = "Проверка прервана".to_string();
                true
            }
        }
    }

    fn btn_recheck(area: Rect) -> Rect {
        Rect::new(area.right() - 196, area.y + 18, 176, 34)
    }

    pub fn on_click(&mut self, x: i32, y: i32, area: Rect, _fonts: &Fonts) {
        if Self::btn_recheck(area).contains(x, y) {
            self.start_check();
        }
    }

    pub fn on_key(&mut self, ev: &KeyEvent, _area: Rect) {
        if ev.code == KEY_ENTER {
            self.start_check();
        }
    }

    pub fn draw(&mut self, c: &mut Canvas, fonts: &Fonts, area: Rect, mouse: Option<(i32, i32)>) {
        if area.w < 360 || area.h < 200 {
            return;
        }
        let hov = |r: Rect| matches!(mouse, Some((mx, my)) if r.contains(mx, my));
        c.fill_rect(area.x, area.y, area.w, area.h, BG1);
        let pad = 22;
        fonts.f22b.draw_clip(c, area.x + pad, area.y + 18, "Графика", TEXT, Some(area));
        fonts.f13.draw_clip(
            c,
            area.x + pad,
            area.y + 48,
            "OpenGL · EGL · Vulkan · WebGL — системная поддержка в Lumen OS",
            TEXT_DIM,
            Some(area),
        );
        let br = Self::btn_recheck(area);
        ui::button(
            c,
            &fonts.f15b,
            br,
            if self.checking { "Проверка…" } else { "Проверить снова" },
            ui::Btn::Ghost,
            hov(br),
            !self.checking,
        );

        let x = area.x + pad;
        let w = area.w - pad * 2;
        let top = area.y + 76;
        let clip = Rect::new(x, top, w, (area.bottom() - 34 - top).max(40));

        // --- OpenGL ---
        let mut rows: Vec<(String, String)> = Vec::new();
        match &self.gl {
            None => rows.push(("Статус".to_string(), "проверка…".to_string())),
            Some(g) if g.ok => {
                rows.push(("Производитель".to_string(), g.vendor.clone()));
                rows.push(("Рендерер".to_string(), g.renderer.clone()));
                if !g.version.is_empty() {
                    rows.push(("Версия".to_string(), g.version.clone()));
                }
                if !g.core.is_empty() && g.core != g.version {
                    rows.push(("Core profile".to_string(), g.core.clone()));
                }
                if !g.gles.is_empty() {
                    rows.push(("OpenGL ES".to_string(), g.gles.clone()));
                }
            }
            Some(g) => rows.push(("Ошибка".to_string(), g.error.clone())),
        }
        let y = draw_card(c, fonts, clip, x, top, w, "OpenGL · Mesa llvmpipe", ACCENT, &rows);

        // --- Vulkan ---
        let mut rows: Vec<(String, String)> = Vec::new();
        match &self.vk {
            None => rows.push(("Статус".to_string(), "проверка…".to_string())),
            Some(v) if v.ok => {
                if !v.loader.is_empty() {
                    rows.push(("Загрузчик".to_string(), format!("Vulkan {}", v.loader)));
                }
                if v.gpus.is_empty() {
                    rows.push(("Устройства".to_string(), "GPU не найдены".to_string()));
                }
                for (i, g) in v.gpus.iter().enumerate() {
                    let name = if g.name.is_empty() {
                        format!("GPU {}", i)
                    } else {
                        g.name.clone()
                    };
                    let ty = gpu_type_ru(&g.dev_type);
                    let title = if ty.is_empty() {
                        name
                    } else {
                        format!("{} — {}", name, ty)
                    };
                    rows.push((format!("GPU {}", i), title));
                    if !g.api.is_empty() {
                        rows.push(("Vulkan API".to_string(), g.api.clone()));
                    }
                    let drv = if g.driver_info.is_empty() { g.driver.clone() } else { g.driver_info.clone() };
                    if !drv.is_empty() {
                        rows.push(("Драйвер".to_string(), drv));
                    }
                    if !g.driver_id.is_empty() {
                        rows.push(("ID драйвера".to_string(), g.driver_id.clone()));
                    }
                }
            }
            Some(v) => rows.push(("Ошибка".to_string(), v.error.clone())),
        }
        let y = draw_card(c, fonts, clip, x, y, w, "Vulkan · lavapipe (libvulkan.so.1)", MINT, &rows);

        // --- WebGL / библиотеки ---
        let has = |p: &str| if Path::new(p).exists() { "есть" } else { "нет" };
        let rows: Vec<(String, String)> = vec![
            (
                "WebGL".to_string(),
                "canvas.getContext('webgl') и 'webgl2' в браузере Lumen".to_string(),
            ),
            (
                "libGL.so.1".to_string(),
                format!("/usr/lib — {}", has("/usr/lib/libGL.so.1")),
            ),
            (
                "libEGL / GLES".to_string(),
                format!(
                    "libEGL {} · libGLESv2 {}",
                    has("/usr/lib/libEGL.so.1"),
                    has("/usr/lib/libGLESv2.so.2")
                ),
            ),
            (
                "libvulkan.so.1".to_string(),
                format!("/usr/lib — {}", has("/usr/lib/libvulkan.so.1")),
            ),
            (
                "lavapipe".to_string(),
                format!("libvulkan_lvp.so — {}", has("/usr/lib/libvulkan_lvp.so")),
            ),
        ];
        draw_card(c, fonts, clip, x, y, w, "WebGL и библиотеки", AMBER, &rows);

        // --- статус-строка ---
        let sb = Rect::new(area.x, area.bottom() - 30, area.w, 30);
        c.fill_rect(sb.x, sb.y, sb.w, sb.h, PANEL_DARK);
        c.fill_rect(sb.x, sb.y, sb.w, 1, BORDER_SOFT);
        let ok = matches!(&self.gl, Some(g) if g.ok) && matches!(&self.vk, Some(v) if v.ok);
        let col = if self.checking {
            AMBER
        } else if ok {
            MINT
        } else {
            DANGER
        };
        let shown = ui::fit_text(&fonts.f13, &self.status, sb.w - 24);
        fonts.f13.draw_clip(
            c,
            sb.x + 12,
            sb.y + (sb.h - fonts.f13.line_height) / 2,
            &shown,
            col,
            Some(sb),
        );
    }
}

/// Карточка с заголовком и строками «подпись — значение». Возвращает y следующей карточки.
fn draw_card(
    c: &mut Canvas,
    fonts: &Fonts,
    clip: Rect,
    x: i32,
    y: i32,
    w: i32,
    title: &str,
    color: u32,
    rows: &[(String, String)],
) -> i32 {
    let h = 34 + rows.len() as i32 * 21 + 10;
    let r = Rect::new(x, y, w, h);
    if r.y < clip.bottom() && r.bottom() > clip.y {
        c.round_rect_a_clip(r, 12.0, SURFACE, 1.0, clip);
        c.round_rect_stroke_a(r, 12.0, BORDER_SOFT, 1.0, 1.0);
        fonts.f15b.draw_clip(c, r.x + 14, r.y + 9, title, color, Some(clip));
        let mut ry = r.y + 34;
        for (k, v) in rows {
            fonts.f13.draw_clip(c, r.x + 14, ry, k, TEXT_MUTE, Some(clip));
            let vx = r.x + 14 + 118;
            let vw = (r.w - 118 - 28).max(40);
            let shown = ui::fit_text(&fonts.f13, v, vw);
            let col = if shown.starts_with("Ошибка") { DANGER } else { TEXT };
            fonts.f13.draw_clip(c, vx, ry, &shown, col, Some(clip));
            ry += 21;
        }
    }
    y + h + 12
}
