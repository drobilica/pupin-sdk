use minifb::Window;
use std::ptr::NonNull;
use x11_dl::xlib::{Display, PMaxSize, PMinSize, XSizeHints, Xlib};

pub struct Desktop {
    xlib: Xlib,
    display: NonNull<Display>,
}

impl Desktop {
    pub fn open() -> Result<Self, String> {
        let xlib = Xlib::open().map_err(|error| error.to_string())?;
        // SAFETY: a null display name asks Xlib to use the current desktop.
        let display = NonNull::new(unsafe { (xlib.XOpenDisplay)(std::ptr::null()) })
            .ok_or("Cannot open the X11 display")?;
        Ok(Self { xlib, display })
    }

    pub fn available(&self) -> (usize, usize) {
        let d = self.display.as_ptr();
        // SAFETY: the default screen belongs to this live X11 connection.
        unsafe {
            let screen = (self.xlib.XDefaultScreen)(d);
            (
                ((self.xlib.XDisplayWidth)(d, screen) as usize).saturating_sub(24),
                ((self.xlib.XDisplayHeight)(d, screen) as usize).saturating_sub(80),
            )
        }
    }

    pub fn resize(&self, window: &Window, width: usize, height: usize) {
        let d = self.display.as_ptr();
        let id = window.get_window_handle() as x11_dl::xlib::Window;
        // SAFETY: minifb exposes the live X11 window ID and XSizeHints is a C integer struct.
        unsafe {
            let mut hints: XSizeHints = std::mem::zeroed();
            hints.flags = PMinSize | PMaxSize;
            hints.min_width = width as i32;
            hints.max_width = hints.min_width;
            hints.min_height = height as i32;
            hints.max_height = hints.min_height;
            (self.xlib.XSetWMNormalHints)(d, id, &mut hints);
            (self.xlib.XResizeWindow)(d, id, width as u32, height as u32);
            (self.xlib.XFlush)(d);
        }
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        // SAFETY: this instance owns the display connection.
        unsafe { (self.xlib.XCloseDisplay)(self.display.as_ptr()) };
    }
}
