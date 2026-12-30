//! Доступ к /dev/fb0 через ioctl + mmap.

use std::ffi::CString;
use std::ptr;

const FBIOGET_VSCREENINFO: u64 = 0x4600;
const FBIOGET_FSCREENINFO: u64 = 0x4602;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FbBitfield {
    offset: u32,
    length: u32,
    msb_right: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FbVarScreeninfo {
    xres: u32,
    yres: u32,
    xres_virtual: u32,
    yres_virtual: u32,
    xoffset: u32,
    yoffset: u32,
    bits_per_pixel: u32,
    grayscale: u32,
    red: FbBitfield,
    green: FbBitfield,
    blue: FbBitfield,
    transp: FbBitfield,
    nonstd: u32,
    activate: u32,
    height: u32,
    width: u32,
    accel_flags: u32,
    pixclock: u32,
    left_margin: u32,
    right_margin: u32,
    upper_margin: u32,
    lower_margin: u32,
    hsync_len: u32,
    vsync_len: u32,
    sync: u32,
    vmode: u32,
    rotate: u32,
    colorspace: u32,
    reserved: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FbFixScreeninfo {
    id: [u8; 16],
    smem_start: u64,
    smem_len: u32,
    type_: u32,
    type_aux: u32,
    visual: u32,
    xpanstep: u16,
    ypanstep: u16,
    ywrapstep: u16,
    line_length: u32,
    mmio_start: u64,
    mmio_len: u32,
    accel: u32,
    capabilities: u16,
    reserved: [u16; 2],
}

pub struct Framebuffer {
    ptr: *mut u8,
    len: usize,
    pub width: i32,
    pub height: i32,
    line_length: usize,
    bpp: u32,
    red_offset: u32,
}

impl Framebuffer {
    /// Открывает первый доступный /dev/fbN и маппит его память.
    pub fn open() -> Result<Framebuffer, String> {
        for n in 0..4 {
            let path = format!("/dev/fb{}", n);
            let cpath = CString::new(path.clone()).unwrap();
            let fd = unsafe { libc::open(cpath.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
            if fd < 0 {
                continue;
            }
            let mut var: FbVarScreeninfo = unsafe { std::mem::zeroed() };
            let mut fix: FbFixScreeninfo = unsafe { std::mem::zeroed() };
            let r1 = unsafe { libc::ioctl(fd, FBIOGET_VSCREENINFO as _, &mut var) };
            let r2 = unsafe { libc::ioctl(fd, FBIOGET_FSCREENINFO as _, &mut fix) };
            if r1 != 0 || r2 != 0 {
                unsafe { libc::close(fd) };
                continue;
            }
            if var.bits_per_pixel != 32 || var.xres == 0 || var.yres == 0 || fix.smem_len == 0 {
                unsafe { libc::close(fd) };
                return Err(format!(
                    "{}: неподдерживаемый формат {}x{}x{}",
                    path, var.xres, var.yres, var.bits_per_pixel
                ));
            }
            let len = fix.smem_len as usize;
            let ptr = unsafe {
                libc::mmap(
                    ptr::null_mut(),
                    len,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_SHARED,
                    fd,
                    0,
                )
            };
            unsafe { libc::close(fd) };
            if ptr == libc::MAP_FAILED {
                return Err(format!("{}: mmap не удался", path));
            }
            return Ok(Framebuffer {
                ptr: ptr as *mut u8,
                len,
                width: var.xres as i32,
                height: var.yres as i32,
                line_length: fix.line_length as usize,
                bpp: var.bits_per_pixel,
                red_offset: var.red.offset,
            });
        }
        Err("не найден /dev/fb0 (модуль DRM/fbdev не загружен?)".to_string())
    }

    /// Копирует кадр (0x00RRGGBB) в видеопамять.
    pub fn present(&self, px: &[u32]) {
        let w = self.width as usize;
        let h = self.height as usize;
        if self.bpp != 32 || self.red_offset != 16 || px.len() < w * h {
            return;
        }
        unsafe {
            if self.line_length == w * 4 {
                let bytes = w * h * 4;
                let n = bytes.min(self.len);
                ptr::copy_nonoverlapping(px.as_ptr() as *const u8, self.ptr, n);
            } else {
                for y in 0..h {
                    let src = px.as_ptr().add(y * w);
                    let dst = self.ptr.add(y * self.line_length) as *mut u32;
                    ptr::copy_nonoverlapping(src, dst, w);
                }
            }
        }
    }

    /// Копирует только прямоугольную область кадра в видеопамять
    /// (частичное обновление экрана — без перерисовки всего буфера).
    pub fn present_rect(&self, px: &[u32], x: i32, y: i32, w: i32, h: i32) {
        if self.bpp != 32 || self.red_offset != 16 || w <= 0 || h <= 0 {
            return;
        }
        let sw = self.width;
        let sh = self.height;
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(sw);
        let y1 = (y + h).min(sh);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let total = (sw as usize) * (sh as usize);
        if px.len() < total {
            return;
        }
        let rw = (x1 - x0) as usize;
        for yy in y0..y1 {
            let src_off = (yy as usize) * (sw as usize) + (x0 as usize);
            let byte_off = (yy as usize) * self.line_length + (x0 as usize) * 4;
            if byte_off >= self.len {
                continue;
            }
            let avail = (self.len - byte_off) / 4;
            let n = rw.min(avail);
            if n == 0 {
                continue;
            }
            unsafe {
                let dst = self.ptr.add(byte_off) as *mut u32;
                ptr::copy_nonoverlapping(px.as_ptr().add(src_off), dst, n);
            }
        }
    }
}

unsafe impl Send for Framebuffer {}
