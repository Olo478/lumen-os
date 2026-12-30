//! Ввод из /dev/input/event* (evdev). Клавиатура и мышь определяются
//! по capabilities/ev и имени устройства. Поддерживаются относительные мыши
//! (EV_REL) и абсолютные указатели (EV_ABS: vmmouse в VMware, USB-планшет QEMU).

use std::fs::{self, File};
use std::os::unix::io::{AsRawFd, RawFd};
use std::time::{Duration, Instant};

pub const EV_SYN: u16 = 0;
pub const EV_KEY: u16 = 1;
pub const EV_REL: u16 = 2;
pub const EV_ABS: u16 = 3;

pub const SYN_REPORT: u16 = 0;

pub const REL_X: u16 = 0;
pub const REL_Y: u16 = 1;
pub const REL_WHEEL: u16 = 8;

pub const ABS_X: u16 = 0;
pub const ABS_Y: u16 = 1;

pub const BTN_LEFT: u16 = 272;
pub const BTN_RIGHT: u16 = 273;
pub const BTN_MIDDLE: u16 = 274;

#[derive(Clone, Debug)]
pub enum InputEvent {
    Key { code: u16, value: i32 },
    MouseMove { dx: i32, dy: i32 },
    /// Абсолютная позиция указателя, нормализованная к 0..=65535.
    MouseMoveAbs { x: i32, y: i32 },
    MouseButton { code: u16, value: i32 },
    Wheel { delta: i32 },
    /// Правый клик (BTN_RIGHT): используется для контекстных действий в приложениях.
    RightClick,
}

/// Периодический тикер кадра через timerfd_create (Linux).
struct TimerFd {
    file: File,
}

impl TimerFd {
    fn new() -> Result<TimerFd, ()> {
        // timerfd_create(CLOCK_MONOTONIC=1, TFD_NONBLOCK|TFD_CLOEXEC)
        let fd = unsafe { libc::syscall(libc::SYS_timerfd_create, 1i32, libc::O_NONBLOCK | libc::O_CLOEXEC) };
        if fd < 0 {
            return Err(());
        }
        #[repr(C)]
        struct Itimerspec {
            it_interval: libc::timespec,
            it_value: libc::timespec,
        }
        // 1/60 с = 16.666 мс
        const NS: i64 = 16_666_667;
        let spec = Itimerspec {
            it_interval: libc::timespec { tv_sec: 0, tv_nsec: NS },
            it_value: libc::timespec { tv_sec: 0, tv_nsec: NS },
        };
        let rc = unsafe { libc::syscall(libc::SYS_timerfd_settime, fd as i32, 0i32, &spec as *const Itimerspec, std::ptr::null_mut::<Itimerspec>()) };
        if rc != 0 {
            unsafe { libc::close(fd as i32) };
            return Err(());
        }
        use std::os::fd::FromRawFd;
        Ok(TimerFd { file: unsafe { File::from_raw_fd(fd as i32) } })
    }

    fn drain(&self) {
        let mut buf = [0u8; 8];
        unsafe {
            libc::read(self.file.as_raw_fd(), buf.as_mut_ptr() as *mut libc::c_void, 8);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DevKind {
    Keyboard,
    Mouse,
    Timer,
}

struct Dev {
    file: File,
    kind: DevKind,
    // Для абсолютной мыши — диапазон оси из EVIOCGABS (если ядро его отдало).
    abs_x: Option<(i32, i32)>,
    abs_y: Option<(i32, i32)>,
    cur_abs_x: Option<i32>,
    cur_abs_y: Option<i32>,
    pending_abs: bool,
    /// Путь к /dev/input/eventN (пустой для таймера); нужен, чтобы не открыть устройство дважды.
    path: String,
}

pub struct Input {
    devs: Vec<Dev>,
    last_scan: Instant,
}

#[repr(C)]
#[derive(Default)]
struct AbsInfo {
    value: i32,
    minimum: i32,
    maximum: i32,
    fuzz: i32,
    flat: i32,
    resolution: i32,
}

/// EVIOCGABS(abs) = _IOR('E', 0x40 + abs, struct input_absinfo).
fn query_abs(fd: RawFd, axis: u16) -> Option<(i32, i32)> {
    let req: u64 =
        (2u64 << 30) | (24u64 << 16) | ((b'E' as u64) << 8) | (0x40u64 + axis as u64);
    let mut info = AbsInfo::default();
    let rc = unsafe { libc::ioctl(fd, req as _, &mut info) };
    if rc == 0 && info.maximum > info.minimum {
        Some((info.minimum, info.maximum))
    } else {
        None
    }
}

fn normalize(v: i32, range: Option<(i32, i32)>) -> i32 {
    let (min, max) = range.unwrap_or((0, 65535));
    let v = v.clamp(min, max) as i64 - min as i64;
    let span = (max as i64 - min as i64).max(1);
    ((v * 65535) / span).clamp(0, 65535) as i32
}

fn read_text(p: &str) -> Option<String> {
    fs::read_to_string(p).ok()
}

fn parse_caps(hex: &str) -> u64 {
    // capabilities/ev — hex-строка в порядке от младшего слова к старшему
    let mut val: u64 = 0;
    for (i, part) in hex.trim().split_whitespace().rev().enumerate() {
        if let Ok(w) = u64::from_str_radix(part, 16) {
            if i < 1 {
                val |= w;
            }
        }
    }
    val
}

impl Input {
    fn add_device(&mut self, path: &str) {
        if self.devs.iter().any(|d| d.path == path) {
            return;
        }
        let file = match fs::OpenOptions::new().read(true).open(path) {
            Ok(f) => f,
            Err(_) => return,
        };
        // non-blocking
        unsafe {
            let fd = file.as_raw_fd();
            let flags = libc::fcntl(fd, libc::F_GETFL);
            if flags >= 0 {
                libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
            }
        }
        let name = path.rsplit('/').next().unwrap_or(path).to_string();
        let dev_name = read_text(&format!("/sys/class/input/{}/device/name", name))
            .unwrap_or_default()
            .trim()
            .to_lowercase();

        let mut is_mouse = false;
        let mut is_kb = false;
        if dev_name.contains("mouse")
            || dev_name.contains("touchpad")
            || dev_name.contains("trackpoint")
            || dev_name.contains("tablet")
        {
            is_mouse = true;
        }
        if dev_name.contains("keyboard")
            || dev_name.contains("kbd")
            || dev_name.contains("at translated")
            || dev_name.contains("qemu")
        {
            if !is_mouse {
                is_kb = true;
            }
        }
        if let Some(ev) = read_text(&format!(
            "/sys/class/input/{}/device/capabilities/ev",
            name
        )) {
            let bits = parse_caps(&ev);
            let has_rel = (bits >> EV_REL) & 1 == 1;
            let has_abs = (bits >> EV_ABS) & 1 == 1;
            if has_rel || has_abs {
                is_mouse = true;
                is_kb = false;
            }
        }
        if is_mouse {
            // Диапазоны осей нужны только абсолютным указателям,
            // но ioctl безопасен и для относительной мыши.
            let fd = file.as_raw_fd();
            let ax = query_abs(fd, ABS_X);
            let ay = query_abs(fd, ABS_Y);
            self.devs.push(Dev {
                file,
                kind: DevKind::Mouse,
                abs_x: ax,
                abs_y: ay,
                cur_abs_x: None,
                cur_abs_y: None,
                pending_abs: false,
                path: path.to_string(),
            });
        } else if is_kb && !self.has_keyboard() {
            self.devs.push(Dev {
                file,
                kind: DevKind::Keyboard,
                abs_x: None,
                abs_y: None,
                cur_abs_x: None,
                cur_abs_y: None,
                pending_abs: false,
                path: path.to_string(),
            });
        }
    }

    fn scan_devices(&mut self) {
        if let Ok(rd) = fs::read_dir("/dev/input") {
            let mut names: Vec<String> = rd
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| n.starts_with("event"))
                .collect();
            names.sort();
            for name in names {
                let path = format!("/dev/input/{}", name);
                self.add_device(&path);
            }
        }
    }

    pub fn open() -> Input {
        let mut input = Input {
            devs: Vec::new(),
            last_scan: Instant::now(),
        };
        input.scan_devices();
        // Тикер 60 Гц (timerfd): позволяет циклу оболочки просыпаться по кадрам,
        // даже если ввода нет, — нужен для плавных анимаций (курсор, док, окна).
        if let Ok(tf) = TimerFd::new() {
            input.devs.push(Dev {
                file: tf.file,
                kind: DevKind::Timer,
                abs_x: None,
                abs_y: None,
                cur_abs_x: None,
                cur_abs_y: None,
                pending_abs: false,
                path: String::new(),
            });
        }
        input
    }

    pub fn has_keyboard(&self) -> bool {
        self.devs.iter().any(|d| d.kind == DevKind::Keyboard)
    }

    pub fn has_mouse(&self) -> bool {
        self.devs.iter().any(|d| d.kind == DevKind::Mouse)
    }

    pub fn mouse_count(&self) -> usize {
        self.devs.iter().filter(|d| d.kind == DevKind::Mouse).count()
    }

    /// Ожидает события (timeout мс) и возвращает их список.
    pub fn poll(&mut self, timeout_ms: i32) -> Vec<InputEvent> {
        let mut events = Vec::new();
        // Раз в секунду подхватываем новые устройства ввода: USB-мышь или
        // клавиатура на реальном железе могут появиться уже после старта оболочки.
        if self.last_scan.elapsed() >= Duration::from_millis(1000) {
            self.last_scan = Instant::now();
            self.scan_devices();
        }
        if self.devs.is_empty() {
            if timeout_ms > 0 {
                unsafe {
                    libc::usleep((timeout_ms as u32) * 1000);
                }
            }
            return events;
        }
        let mut fds: Vec<libc::pollfd> = self
            .devs
            .iter()
            .map(|d| libc::pollfd {
                fd: d.file.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            })
            .collect();
        let rc = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout_ms) };
        if rc <= 0 {
            return events;
        }
        let mut dead: Vec<usize> = Vec::new();
        for (i, dev) in self.devs.iter_mut().enumerate() {
            if fds[i].revents & libc::POLLIN == 0 {
                if fds[i].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0
                    && dev.kind != DevKind::Timer
                {
                    dead.push(i);
                }
                continue;
            }
            if dev.kind == DevKind::Timer {
                let mut buf = [0u8; 8];
                unsafe {
                    libc::read(dev.file.as_raw_fd(), buf.as_mut_ptr() as *mut libc::c_void, 8);
                }
                continue;
            }
            // input_event на x86_64: 16 байт timeval + u16 type + u16 code + i32 value
            let mut buf = [0u8; 24 * 32];
            loop {
                let n = unsafe {
                    libc::read(
                        dev.file.as_raw_fd(),
                        buf.as_mut_ptr() as *mut libc::c_void,
                        buf.len(),
                    )
                };
                if n <= 0 {
                    break;
                }
                let n = n as usize;
                let mut off = 0;
                while off + 24 <= n {
                    let typ = u16::from_le_bytes([buf[off + 16], buf[off + 17]]);
                    let code = u16::from_le_bytes([buf[off + 18], buf[off + 19]]);
                    let value = i32::from_le_bytes([
                        buf[off + 20],
                        buf[off + 21],
                        buf[off + 22],
                        buf[off + 23],
                    ]);
                    off += 24;
                    match dev.kind {
                        DevKind::Timer => {}
                        DevKind::Keyboard => {
                            if typ == EV_KEY && (value == 0 || value == 1 || value == 2) {
                                events.push(InputEvent::Key { code, value });
                            }
                        }
                        DevKind::Mouse => match typ {
                            EV_REL => match code {
                                REL_X => events.push(InputEvent::MouseMove { dx: value, dy: 0 }),
                                REL_Y => events.push(InputEvent::MouseMove { dx: 0, dy: value }),
                                REL_WHEEL => events.push(InputEvent::Wheel { delta: value }),
                                _ => {}
                            },
                            EV_ABS => match code {
                                ABS_X => {
                                    dev.cur_abs_x = Some(value);
                                    dev.pending_abs = true;
                                }
                                ABS_Y => {
                                    dev.cur_abs_y = Some(value);
                                    dev.pending_abs = true;
                                }
                                _ => {}
                            },
                            EV_SYN => {
                                if code == SYN_REPORT && dev.pending_abs {
                                    dev.pending_abs = false;
                                    if let (Some(x), Some(y)) = (dev.cur_abs_x, dev.cur_abs_y)
                                    {
                                        events.push(InputEvent::MouseMoveAbs {
                                            x: normalize(x, dev.abs_x),
                                            y: normalize(y, dev.abs_y),
                                        });
                                    }
                                }
                            }
                            EV_KEY => {
                                if value == 0 || value == 1 {
                                    if code == BTN_RIGHT && value == 1 {
                                        events.push(InputEvent::RightClick);
                                    } else {
                                        events.push(InputEvent::MouseButton { code, value });
                                    }
                                }
                            }
                            _ => {}
                        },
                    }
                }
            }
        }
        if !dead.is_empty() {
            for &i in dead.iter().rev() {
                self.devs.remove(i);
            }
        }
        events
    }
}
