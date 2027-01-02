//! lumen3d — простая 3D-игра Lumen OS («Lumen 3D: собери кубы»).
//! Упаковывается в формат .LOEF (Lumen OS Executable File) скриптом
//! scripts/make_loef.py и запускается двойным кликом по файлу в «Файлах»
//! или по ярлыку на рабочем столе.
//!
//! Управление: ← → / A D — маневр между полосами, Пробел / ↑ / W — прыжок,
//! Enter — начать / сыграть ещё, Esc — выход на рабочий стол.

use std::time::Instant;

use lumen_ui::{Canvas, Font, Framebuffer, Input, InputEvent, Rect};

const KEY_ESC: u16 = 1;
const KEY_ENTER: u16 = 28;
const KEY_SPACE: u16 = 57;
const KEY_UP: u16 = 103;
const KEY_LEFT: u16 = 105;
const KEY_RIGHT: u16 = 106;
const KEY_A: u16 = 30;
const KEY_D: u16 = 32;
const KEY_W: u16 = 17;
const KEY_R: u16 = 19;
const MOUSE_LEFT: u16 = 272;

const FONT_30B: &[u8] = include_bytes!("../../../assets/font_30b.bin");
const FONT_22B: &[u8] = include_bytes!("../../../assets/font_22b.bin");
const FONT_17B: &[u8] = include_bytes!("../../../assets/font_17b.bin");
const FONT_13: &[u8] = include_bytes!("../../../assets/font_13.bin");

const NEAR: f32 = 0.14;
const LANES: [f32; 4] = [-3.15, -1.05, 1.05, 3.15];
const FOG_COLOR: u32 = 0x0d1a2e;
const LIGHT_DIR: [f32; 3] = [0.351, 0.822, -0.451];

// ------------------------------------------------------------------ математика

#[derive(Clone, Copy)]
struct V3 {
    x: f32,
    y: f32,
    z: f32,
}

impl V3 {
    const fn new(x: f32, y: f32, z: f32) -> V3 {
        V3 { x, y, z }
    }
    fn add(self, o: V3) -> V3 {
        V3::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
    fn sub(self, o: V3) -> V3 {
        V3::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
    fn scale(self, s: f32) -> V3 {
        V3::new(self.x * s, self.y * s, self.z * s)
    }
    fn dot(self, o: V3) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    fn cross(self, o: V3) -> V3 {
        V3::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }
    fn len(self) -> f32 {
        self.dot(self).sqrt()
    }
    fn norm(self) -> V3 {
        let l = self.len();
        if l > 1e-6 {
            self.scale(1.0 / l)
        } else {
            self
        }
    }
}

fn rot_y(p: V3, yaw: f32) -> V3 {
    let (s, c) = yaw.sin_cos();
    V3::new(p.x * c + p.z * s, p.y, -p.x * s + p.z * c)
}

fn rot_z(p: V3, ang: f32) -> V3 {
    let (s, c) = ang.sin_cos();
    V3::new(p.x * c - p.y * s, p.x * s + p.y * c, p.z)
}

struct Camera {
    pos: V3,
    right: V3,
    up: V3,
    fwd: V3,
    focal: f32,
    cx: f32,
    cy: f32,
}

impl Camera {
    fn new(pos: V3, target: V3, w: i32, h: i32, fov_deg: f32) -> Camera {
        let fwd = target.sub(pos).norm();
        let world_up = V3::new(0.0, 1.0, 0.0);
        let right = world_up.cross(fwd).norm();
        let up = fwd.cross(right).norm();
        let focal = (h as f32 * 0.5) / (fov_deg.to_radians() * 0.5).tan();
        Camera {
            pos,
            right,
            up,
            fwd,
            focal,
            cx: w as f32 * 0.5,
            cy: h as f32 * 0.5,
        }
    }
    fn to_cam(&self, p: V3) -> V3 {
        let d = p.sub(self.pos);
        V3::new(d.dot(self.right), d.dot(self.up), d.dot(self.fwd))
    }
    /// Проецирует точку в координатах камеры (z > 0) в экранные (x, y, 1/z).
    fn project(&self, c: V3) -> (f32, f32, f32) {
        let inv = 1.0 / c.z;
        (
            self.cx + c.x * self.focal * inv,
            self.cy - c.y * self.focal * inv,
            inv,
        )
    }
}

fn shade(color: u32, k: f32) -> u32 {
    let r = ((((color >> 16) & 0xFF) as f32) * k).clamp(0.0, 255.0) as u32;
    let g = ((((color >> 8) & 0xFF) as f32) * k).clamp(0.0, 255.0) as u32;
    let b = (((color & 0xFF) as f32) * k).clamp(0.0, 255.0) as u32;
    (r << 16) | (g << 8) | b
}

fn fog_mix(color: u32, fog: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |s: u32| -> u32 {
        let a = ((color >> s) & 0xFF) as f32;
        let b = ((fog >> s) & 0xFF) as f32;
        (a + (b - a) * t).clamp(0.0, 255.0) as u32
    };
    (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

// ------------------------------------------------------------------ рендерер

struct Renderer {
    w: i32,
    h: i32,
    zbuf: Vec<f32>,
}

impl Renderer {
    fn new(w: i32, h: i32) -> Renderer {
        Renderer {
            w,
            h,
            zbuf: vec![0.0; (w * h) as usize],
        }
    }
    fn clear_z(&mut self) {
        for z in self.zbuf.iter_mut() {
            *z = 0.0;
        }
    }

    fn raster(
        &mut self,
        px: &mut [u32],
        a: (f32, f32, f32),
        b: (f32, f32, f32),
        c: (f32, f32, f32),
        color: u32,
    ) {
        let (x0, y0, z0) = a;
        let (x1, y1, z1) = b;
        let (x2, y2, z2) = c;
        let area = (x1 - x0) * (y2 - y0) - (x2 - x0) * (y1 - y0);
        if area.abs() < 1e-6 {
            return;
        }
        let minx = (x0.min(x1).min(x2).floor() as i32).max(0);
        let maxx = (x0.max(x1).max(x2).ceil() as i32).min(self.w - 1);
        let miny = (y0.min(y1).min(y2).floor() as i32).max(0);
        let maxy = (y0.max(y1).max(y2).ceil() as i32).min(self.h - 1);
        if minx > maxx || miny > maxy {
            return;
        }
        let inv_area = 1.0 / area;
        let w = self.w as usize;
        for y in miny..=maxy {
            let py = y as f32 + 0.5;
            let row = (y as usize) * w;
            for x in minx..=maxx {
                let pxx = x as f32 + 0.5;
                let w0 = ((x1 - pxx) * (y2 - py) - (x2 - pxx) * (y1 - py)) * inv_area;
                let w1 = ((x2 - pxx) * (y0 - py) - (x0 - pxx) * (y2 - py)) * inv_area;
                let w2 = 1.0 - w0 - w1;
                if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                    let invz = w0 * z0 + w1 * z1 + w2 * z2;
                    let idx = row + x as usize;
                    if invz > self.zbuf[idx] {
                        self.zbuf[idx] = invz;
                        px[idx] = color;
                    }
                }
            }
        }
    }

    /// Треугольник в координатах камеры: отсечение по ближней плоскости + растеризация.
    fn tri(&mut self, px: &mut [u32], cam: &Camera, a: V3, b: V3, c: V3, color: u32) {
        let poly = [a, b, c];
        let mut out: Vec<V3> = Vec::with_capacity(5);
        for i in 0..3 {
            let p = poly[i];
            let q = poly[(i + 1) % 3];
            let pin = p.z >= NEAR;
            let qin = q.z >= NEAR;
            if pin {
                out.push(p);
            }
            if pin != qin {
                let t = (NEAR - p.z) / (q.z - p.z);
                out.push(V3::new(
                    p.x + (q.x - p.x) * t,
                    p.y + (q.y - p.y) * t,
                    NEAR,
                ));
            }
        }
        if out.len() < 3 {
            return;
        }
        let proj: Vec<(f32, f32, f32)> = out.iter().map(|v| cam.project(*v)).collect();
        for i in 1..proj.len() - 1 {
            self.raster(px, proj[0], proj[i], proj[i + 1], color);
        }
    }
}

fn draw_quad_flat(
    r: &mut Renderer,
    px: &mut [u32],
    cam: &Camera,
    a: V3,
    b: V3,
    c: V3,
    d: V3,
    color: u32,
) {
    let ca = cam.to_cam(a);
    let cb = cam.to_cam(b);
    let cc = cam.to_cam(c);
    let cd = cam.to_cam(d);
    r.tri(px, cam, ca, cb, cc, color);
    r.tri(px, cam, ca, cc, cd, color);
}

fn grid_line(c: &mut Canvas, cam: &Camera, a: V3, b: V3, color: u32) {
    let mut ca = cam.to_cam(a);
    let mut cb = cam.to_cam(b);
    if ca.z < NEAR && cb.z < NEAR {
        return;
    }
    if ca.z < NEAR {
        let t = (NEAR - ca.z) / (cb.z - ca.z);
        ca = V3::new(
            ca.x + (cb.x - ca.x) * t,
            ca.y + (cb.y - ca.y) * t,
            NEAR,
        );
    } else if cb.z < NEAR {
        let t = (NEAR - cb.z) / (ca.z - cb.z);
        cb = V3::new(
            cb.x + (ca.x - cb.x) * t,
            cb.y + (ca.y - cb.y) * t,
            NEAR,
        );
    }
    let (mut x0, mut y0, _) = cam.project(ca);
    let (x1, y1, _) = cam.project(cb);
    let dx = x1 - x0;
    let dy = y1 - y0;
    let steps = dx.abs().max(dy.abs()).ceil() as i32;
    if steps <= 0 || steps > 6000 {
        return;
    }
    let sx = dx / steps as f32;
    let sy = dy / steps as f32;
    let w = c.w as usize;
    let h = c.h as usize;
    for _ in 0..=steps {
        let xi = x0.round() as i32;
        let yi = y0.round() as i32;
        if xi >= 0 && yi >= 0 && (xi as usize) < w && (yi as usize) < h {
            c.px[(yi as usize) * w + xi as usize] = color;
        }
        x0 += sx;
        y0 += sy;
    }
}

fn draw_shadow(r: &mut Renderer, px: &mut [u32], cam: &Camera, x: f32, y: f32, z: f32, half: f32) {
    let col = 0x071120;
    draw_quad_flat(
        r,
        px,
        cam,
        V3::new(x - half, y, z - half),
        V3::new(x + half, y, z - half),
        V3::new(x + half, y, z + half),
        V3::new(x - half, y, z + half),
        col,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_box(
    r: &mut Renderer,
    px: &mut [u32],
    cam: &Camera,
    center: V3,
    half: V3,
    yaw: f32,
    roll: f32,
    base: u32,
    light: V3,
) {
    let local = [
        V3::new(-half.x, -half.y, -half.z),
        V3::new(half.x, -half.y, -half.z),
        V3::new(half.x, half.y, -half.z),
        V3::new(-half.x, half.y, -half.z),
        V3::new(-half.x, -half.y, half.z),
        V3::new(half.x, -half.y, half.z),
        V3::new(half.x, half.y, half.z),
        V3::new(-half.x, half.y, half.z),
    ];
    let mut world = [V3::new(0.0, 0.0, 0.0); 8];
    for i in 0..8 {
        let p = rot_z(rot_y(local[i], yaw), roll);
        world[i] = center.add(p);
    }
    let faces: [([usize; 4], V3); 6] = [
        ([0, 3, 2, 1], V3::new(0.0, 0.0, -1.0)),
        ([4, 5, 6, 7], V3::new(0.0, 0.0, 1.0)),
        ([0, 4, 7, 3], V3::new(-1.0, 0.0, 0.0)),
        ([1, 2, 6, 5], V3::new(1.0, 0.0, 0.0)),
        ([3, 7, 6, 2], V3::new(0.0, 1.0, 0.0)),
        ([0, 1, 5, 4], V3::new(0.0, -1.0, 0.0)),
    ];
    for (idx, nlocal) in faces.iter() {
        let n = rot_z(rot_y(*nlocal, yaw), roll).norm();
        let fc = world[idx[0]]
            .add(world[idx[1]])
            .add(world[idx[2]])
            .add(world[idx[3]])
            .scale(0.25);
        // Отсечение нелицевых граней (куб выпуклый).
        if n.dot(fc.sub(cam.pos)) >= 0.0 {
            continue;
        }
        let mut cv = [V3::new(0.0, 0.0, 0.0); 4];
        let mut any_front = false;
        for k in 0..4 {
            cv[k] = cam.to_cam(world[idx[k]]);
            if cv[k].z >= NEAR {
                any_front = true;
            }
        }
        if !any_front {
            continue;
        }
        let depth = cam.to_cam(fc).z.max(0.0);
        let fog = ((depth - 10.0) / 34.0).clamp(0.0, 0.92);
        let ndl = n.dot(light).max(0.0);
        let mut k = 0.40 + 0.60 * ndl;
        if n.y > 0.5 {
            k += 0.08;
        }
        let color = fog_mix(shade(base, k), FOG_COLOR, fog);
        r.tri(px, cam, cv[0], cv[1], cv[2], color);
        r.tri(px, cam, cv[0], cv[2], cv[3], color);
    }
}

// ------------------------------------------------------------------ фон

fn build_sky(w: i32, h: i32) -> Vec<u32> {
    let mut px = vec![0u32; (w * h) as usize];
    let wu = w as usize;
    let hu = h as usize;
    let horizon = (hu as f32 * 0.40) as usize;
    for y in 0..hu {
        let c = if y < horizon {
            let t = y as f32 / horizon.max(1) as f32;
            let e = t * t;
            let lerp = |a: f32, b: f32| -> u32 { (a + (b - a) * e) as u32 };
            (lerp(5.0, 20.0) << 16) | (lerp(8.0, 36.0) << 8) | lerp(20.0, 82.0)
        } else {
            let t = (y - horizon) as f32 / (hu - horizon).max(1) as f32;
            let lerp = |a: f32, b: f32| -> u32 { (a + (b - a) * t) as u32 };
            (lerp(10.0, 6.0) << 16) | (lerp(20.0, 11.0) << 8) | lerp(42.0, 20.0)
        };
        for x in 0..wu {
            px[y * wu + x] = c;
        }
    }
    // звёзды в верхней части неба (детерминированный LCG)
    let mut seed: u32 = 0x9E37_79B9;
    let mut next = || -> u32 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed
    };
    for _ in 0..140 {
        let x = (next() as usize) % wu;
        let y = (next() as usize) % horizon.saturating_sub(4).max(1);
        let b = 90 + (next() % 130) as u32;
        let col = (b << 16) | ((b - 20) << 8) | b;
        px[y * wu + x] = col;
    }
    // мягкое свечение у горизонта
    let glow_y = horizon;
    for dy in 0..10usize {
        if glow_y + dy >= hu {
            break;
        }
        let a = 0.08 * (1.0 - dy as f32 / 10.0);
        for x in 0..wu {
            let idx = (glow_y + dy) * wu + x;
            px[idx] = fog_mix(px[idx], 0x2a5fa8, a);
        }
    }
    px
}

fn blit_scaled(dst: &mut [u32], dw: i32, dh: i32, src: &[u32], sw: i32, sh: i32) {
    let dwu = dw as usize;
    let dhu = dh as usize;
    let swu = sw as usize;
    let shu = sh as usize;
    if dwu == swu && dhu == shu {
        let n = swu * shu;
        dst[..n].copy_from_slice(&src[..n]);
        return;
    }
    let mut xmap = vec![0usize; dwu];
    for (x, m) in xmap.iter_mut().enumerate() {
        *m = (x * swu / dwu).min(swu - 1);
    }
    for y in 0..dhu {
        let sy = (y * shu / dhu).min(shu - 1);
        let srow = &src[sy * swu..(sy + 1) * swu];
        let drow = &mut dst[y * dwu..(y + 1) * dwu];
        for (x, d) in drow.iter_mut().enumerate() {
            *d = srow[xmap[x]];
        }
    }
}

// ------------------------------------------------------------------ игра

#[derive(Clone, Copy, PartialEq)]
enum GState {
    Intro,
    Playing,
    Over,
}

struct Entity {
    kind: u8, // 1 — препятствие, 2 — жёлтый куб (монета)
    x: f32,
    z: f32,
    phase: f32,
    dead: bool,
}

struct Game {
    state: GState,
    lane: usize,
    px: f32,
    py: f32,
    vy: f32,
    on_ground: bool,
    tilt: f32,
    score: u32,
    lives: i32,
    best: u32,
    speed: f32,
    dist: f32,
    spawn_t: f32,
    ents: Vec<Entity>,
    flash: f32,
    invuln: f32,
    shake: f32,
    t: f32,
    rng: u32,
}

impl Game {
    fn new() -> Game {
        Game {
            state: GState::Intro,
            lane: 1,
            px: LANES[1],
            py: 0.0,
            vy: 0.0,
            on_ground: true,
            tilt: 0.0,
            score: 0,
            lives: 3,
            best: 0,
            speed: 8.5,
            dist: 0.0,
            spawn_t: 0.7,
            ents: Vec::new(),
            flash: 0.0,
            invuln: 0.0,
            shake: 0.0,
            t: 0.0,
            rng: 0x1234_5678,
        }
    }
    fn rnd(&mut self) -> u32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        x
    }
    fn rndf(&mut self) -> f32 {
        (self.rnd() & 0xFF_FFFF) as f32 / 16_777_216.0
    }
    fn reset(&mut self) {
        self.state = GState::Playing;
        self.lane = 1;
        self.px = LANES[1];
        self.py = 0.0;
        self.vy = 0.0;
        self.on_ground = true;
        self.tilt = 0.0;
        self.score = 0;
        self.lives = 3;
        self.speed = 8.5;
        self.dist = 0.0;
        self.spawn_t = 0.8;
        self.ents.clear();
        self.flash = 0.0;
        self.invuln = 0.0;
        self.shake = 0.0;
        eprintln!("lumen3d: start game");
    }
    /// Возвращает true, если игра хочет выйти.
    fn on_key(&mut self, code: u16, value: i32) -> bool {
        if value != 1 {
            return false;
        }
        if code == KEY_ESC {
            return true;
        }
        match self.state {
            GState::Intro => {
                if matches!(code, KEY_ENTER | KEY_SPACE) {
                    self.reset();
                }
            }
            GState::Over => {
                if matches!(code, KEY_ENTER | KEY_SPACE | KEY_R) {
                    self.reset();
                }
            }
            GState::Playing => match code {
                KEY_LEFT | KEY_A => {
                    self.lane = self.lane.saturating_sub(1);
                }
                KEY_RIGHT | KEY_D => {
                    if self.lane + 1 < LANES.len() {
                        self.lane += 1;
                    }
                }
                KEY_SPACE | KEY_UP | KEY_W => {
                    if self.on_ground {
                        self.vy = 5.7;
                        self.on_ground = false;
                    }
                }
                _ => {}
            },
        }
        false
    }
    /// Клик левой кнопкой мыши: на стартовом экране и экране «Игра окончена» —
    /// начать/сыграть ещё раз, в игре — прыжок.
    fn on_mouse_click(&mut self) -> bool {
        match self.state {
            GState::Intro | GState::Over => self.reset(),
            GState::Playing => {
                if self.on_ground {
                    self.vy = 5.7;
                    self.on_ground = false;
                }
            }
        }
        false
    }
    fn update(&mut self, dt: f32) {
        self.t += dt;
        self.flash = (self.flash - dt).max(0.0);
        self.invuln = (self.invuln - dt).max(0.0);
        self.shake = (self.shake - dt).max(0.0);
        // плавный переход между полосами
        let target = LANES[self.lane];
        let d = target - self.px;
        self.px += d * (dt * 11.0).min(1.0);
        let tilt_t = (d * 0.6).clamp(-0.35, 0.35);
        self.tilt += (tilt_t - self.tilt) * (dt * 10.0).min(1.0);
        if !self.on_ground {
            self.vy -= 16.0 * dt;
            self.py += self.vy * dt;
            if self.py <= 0.0 {
                self.py = 0.0;
                self.vy = 0.0;
                self.on_ground = true;
            }
        }
        match self.state {
            GState::Intro => {
                self.dist += 2.2 * dt;
            }
            GState::Playing => {
                self.speed = (8.5 + self.score as f32 * 0.35).min(17.0);
                self.dist += self.speed * dt;
                self.spawn_t -= dt;
                if self.spawn_t <= 0.0 {
                    self.spawn_t = (0.66 - self.score as f32 * 0.015).max(0.38);
                    self.spawn_row();
                }
                let mut hit = false;
                let mut got = 0u32;
                for e in self.ents.iter_mut() {
                    e.z -= self.speed * dt;
                    e.phase += dt;
                    if e.dead {
                        continue;
                    }
                    let dx = (self.px - e.x).abs();
                    if e.kind == 1 {
                        if e.z.abs() < 0.85 && dx < 0.78 && self.py < 1.02 && self.invuln <= 0.0 {
                            e.dead = true;
                            hit = true;
                        }
                    } else if e.kind == 2 && e.z.abs() < 0.85 && dx < 0.78 {
                        e.dead = true;
                        got += 1;
                    }
                }
                self.ents.retain(|e| !e.dead && e.z > -8.0);
                if got > 0 {
                    self.score += got;
                }
                if hit {
                    self.lives -= 1;
                    self.flash = 0.35;
                    self.shake = 0.35;
                    self.invuln = 1.1;
                    if self.lives <= 0 {
                        self.state = GState::Over;
                        if self.score > self.best {
                            self.best = self.score;
                        }
                        eprintln!("lumen3d: game over, score={}", self.score);
                    }
                }
            }
            GState::Over => {
                self.dist += 0.5 * dt;
            }
        }
    }
    fn spawn_row(&mut self) {
        let mut kinds = [0u8; 4];
        let mut obstacles = 0;
        for k in kinds.iter_mut() {
            let r = self.rndf();
            if r < 0.34 {
                *k = 1;
                obstacles += 1;
            } else if r < 0.60 {
                *k = 2;
            }
        }
        if obstacles == 4 {
            let i = (self.rnd() % 4) as usize;
            kinds[i] = if self.rnd() % 2 == 0 { 2 } else { 0 };
        }
        for (i, k) in kinds.iter().enumerate() {
            if *k != 0 {
                let jitter = (self.rnd() % 4) as f32 * 0.3;
                let phase = (self.rnd() % 628) as f32 / 100.0;
                self.ents.push(Entity {
                    kind: *k,
                    x: LANES[i],
                    z: 42.0 + jitter,
                    phase,
                    dead: false,
                });
            }
        }
    }
    fn state_name(&self) -> &'static str {
        match self.state {
            GState::Intro => "intro",
            GState::Playing => "playing",
            GState::Over => "over",
        }
    }
}

// ------------------------------------------------------------------ отрисовка

fn draw_intro(c: &mut Canvas, w: i32, h: i32, f30b: &Font, f22b: &Font, f17b: &Font, f13: &Font) {
    let pw = (w - 70).min(600);
    let ph = 268;
    let pr = Rect::new((w - pw) / 2, (h - ph) / 2 - 6, pw, ph);
    c.round_rect_a(pr, 18.0, 0x0a1526, 0.87);
    c.round_rect_stroke_a(pr, 18.0, 0x3f8cff, 1.5, 0.55);
    f30b.draw_centered(c, pr, pr.y + 20, "LUMEN 3D", 0x63d8ff);
    f17b.draw_centered(
        c,
        pr,
        pr.y + 74,
        "Собери жёлтые кубы и не врезайся в красные",
        0xd9e9f8,
    );
    f13.draw_centered(
        c,
        pr,
        pr.y + 116,
        "← →  или  A D  — маневр между полосами",
        0x9fc2e0,
    );
    f13.draw_centered(c, pr, pr.y + 140, "Пробел  /  ↑  /  W  — прыжок", 0x9fc2e0);
    f22b.draw_centered(c, pr, pr.y + 186, "Enter или клик — начать  ·  Esc — выход", 0xffe082);
    let _ = h;
}

fn draw_over(
    c: &mut Canvas,
    w: i32,
    h: i32,
    score: u32,
    best: u32,
    f30b: &Font,
    f22b: &Font,
    f17b: &Font,
    f13: &Font,
) {
    let pw = (w - 70).min(540);
    let ph = 226;
    let pr = Rect::new((w - pw) / 2, (h - ph) / 2 - 6, pw, ph);
    c.round_rect_a(pr, 18.0, 0x140d18, 0.88);
    c.round_rect_stroke_a(pr, 18.0, 0xff5f6d, 1.5, 0.6);
    f30b.draw_centered(c, pr, pr.y + 20, "ИГРА ОКОНЧЕНА", 0xff7b87);
    f17b.draw_centered(
        c,
        pr,
        pr.y + 84,
        &format!("Очки: {}   ·   Лучший результат: {}", score, best),
        0xe9f2fb,
    );
    f22b.draw_centered(c, pr, pr.y + 140, "Enter или клик — ещё раз  ·  Esc — выход", 0xffe082);
    let _ = (h, f13);
}

impl Game {
    fn render(
        &self,
        c: &mut Canvas,
        r: &mut Renderer,
        sky: &[u32],
        w: i32,
        h: i32,
        f30b: &Font,
        f22b: &Font,
        f17b: &Font,
        f13: &Font,
    ) {
        c.px.copy_from_slice(sky);
        r.clear_z();
        let shake_x = if self.shake > 0.0 {
            (self.t * 95.0).sin() * self.shake * 0.22
        } else {
            0.0
        };
        let cam = Camera::new(
            V3::new(shake_x, 3.45, -6.9),
            V3::new(shake_x * 0.4, 1.05, 5.5),
            w,
            h,
            58.0,
        );
        let light = V3::new(LIGHT_DIR[0], LIGHT_DIR[1], LIGHT_DIR[2]).norm();

        // земля и сетка
        draw_quad_flat(
            r,
            &mut c.px,
            &cam,
            V3::new(-28.0, 0.0, -4.0),
            V3::new(28.0, 0.0, -4.0),
            V3::new(28.0, 0.0, 52.0),
            V3::new(-28.0, 0.0, 52.0),
            FOG_COLOR,
        );
        for i in -8..=8 {
            let x = i as f32 * 2.0;
            grid_line(c, &cam, V3::new(x, 0.012, -3.0), V3::new(x, 0.012, 14.0), 0x2b5f96);
            grid_line(c, &cam, V3::new(x, 0.012, 14.0), V3::new(x, 0.012, 30.0), 0x1d4068);
            grid_line(c, &cam, V3::new(x, 0.012, 30.0), V3::new(x, 0.012, 46.0), 0x122948);
        }
        let scroll = self.dist % 2.0;
        let mut k = 0;
        while k < 26 {
            let z = k as f32 * 2.0 - scroll - 2.0;
            if z > -2.5 && z < 46.0 {
                let col = if z < 14.0 {
                    0x2b5f96
                } else if z < 30.0 {
                    0x1d4068
                } else {
                    0x122948
                };
                grid_line(c, &cam, V3::new(-16.0, 0.012, z), V3::new(16.0, 0.012, z), col);
            }
            k += 1;
        }

        // препятствия и монеты
        for e in &self.ents {
            if e.kind == 1 {
                draw_box(
                    r,
                    &mut c.px,
                    &cam,
                    V3::new(e.x, 0.8, e.z),
                    V3::new(0.46, 0.8, 0.46),
                    0.0,
                    0.0,
                    0xff5261,
                    light,
                );
            } else if e.kind == 2 {
                let bob = (self.t * 3.0 + e.phase).sin() * 0.12;
                draw_box(
                    r,
                    &mut c.px,
                    &cam,
                    V3::new(e.x, 1.15 + bob, e.z),
                    V3::new(0.3, 0.3, 0.3),
                    self.t * 2.4 + e.phase,
                    0.35,
                    0xffd24a,
                    light,
                );
            }
        }

        // игрок / демо-куб в меню
        let blink = self.invuln > 0.0 && ((self.t * 14.0) as i32) % 2 == 0;
        if !blink {
            if self.state == GState::Intro {
                let cy = 1.15 + (self.t * 1.6).sin() * 0.12;
                draw_box(
                    r,
                    &mut c.px,
                    &cam,
                    V3::new(0.0, cy, 1.2),
                    V3::new(0.42, 0.42, 0.42),
                    self.t * 0.9,
                    0.0,
                    0x46d5ff,
                    light,
                );
            } else {
                let sh = (1.0 - self.py * 0.35).clamp(0.35, 1.0);
                draw_shadow(r, &mut c.px, &cam, self.px, 0.02, 0.0, 0.42 * sh);
                draw_box(
                    r,
                    &mut c.px,
                    &cam,
                    V3::new(self.px, 0.45 + self.py, 0.0),
                    V3::new(0.4, 0.4, 0.4),
                    self.t * 1.4,
                    -self.tilt,
                    0x46d5ff,
                    light,
                );
            }
        }

        if self.flash > 0.0 {
            c.fill_rect_a(0, 0, w, h, 0xff2b3a, (self.flash * 1.4).min(0.55));
        }

        match self.state {
            GState::Playing => {
                f22b.draw(c, 20, 16, &format!("ОЧКИ  {}", self.score), 0xeaf5ff);
                let lv = format!("ЖИЗНИ  {}", self.lives.max(0));
                let tw = f22b.text_width(&lv);
                f22b.draw(c, w - 20 - tw, 16, &lv, 0xeaf5ff);
                let hint = "← → / A D — маневр  ·  Пробел / ↑ / клик — прыжок  ·  Esc — выход";
                let hw = f13.text_width(hint);
                f13.draw(c, (w - hw) / 2, h - 26, hint, 0x9fb7cc);
            }
            GState::Intro => draw_intro(c, w, h, f30b, f22b, f17b, f13),
            GState::Over => draw_over(c, w, h, self.score, self.best, f30b, f22b, f17b, f13),
        }
    }
}

fn main() {
    let fb = match Framebuffer::open() {
        Ok(f) => f,
        Err(e) => {
            eprintln!("lumen3d: {}", e);
            std::process::exit(1);
        }
    };
    let mut input = Input::open();
    let (rw, rh) = if fb.width >= 960 && fb.height >= 600 {
        (640, 400)
    } else {
        (fb.width, fb.height)
    };
    let mut canvas = Canvas::new(rw, rh);
    let mut out = vec![0u32; (fb.width * fb.height) as usize];
    let mut renderer = Renderer::new(rw, rh);
    let sky = build_sky(rw, rh);
    let f30b = Font::load(FONT_30B);
    let f22b = Font::load(FONT_22B);
    let f17b = Font::load(FONT_17B);
    let f13 = Font::load(FONT_13);
    let mut game = Game::new();
    eprintln!(
        "lumen3d: start (fb {}x{}, render {}x{})",
        fb.width, fb.height, rw, rh
    );

    let mut last = Instant::now();
    let mut perf_last = Instant::now();
    let mut frames = 0u32;
    loop {
        let events = input.poll(16);
        let mut quit = false;
        for ev in &events {
            match ev {
                InputEvent::Key { code, value } => {
                    if game.on_key(*code, *value) {
                        quit = true;
                    }
                }
                InputEvent::MouseButton { code, value } => {
                    if *code == MOUSE_LEFT && *value == 1 && game.on_mouse_click() {
                        quit = true;
                    }
                }
                _ => {}
            }
        }
        if quit {
            break;
        }
        let now = Instant::now();
        let dt = now.duration_since(last).as_secs_f32().min(0.05);
        last = now;
        game.update(dt);
        game.render(&mut canvas, &mut renderer, &sky, rw, rh, &f30b, &f22b, &f17b, &f13);
        blit_scaled(&mut out, fb.width, fb.height, &canvas.px, rw, rh);
        fb.present(&out);
        frames += 1;
        if now.duration_since(perf_last).as_secs_f32() >= 3.0 {
            let s = now.duration_since(perf_last).as_secs_f32().max(0.001);
            eprintln!(
                "lumen3d: perf fps={:.1} state={} score={} lives={}",
                frames as f32 / s,
                game.state_name(),
                game.score,
                game.lives
            );
            perf_last = now;
            frames = 0;
        }
    }
    eprintln!(
        "lumen3d: exit (score={}, best={})",
        game.score, game.best
    );
}
