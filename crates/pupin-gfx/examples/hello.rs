//! The smallest pupin-gfx app, and the loop the pupin-apps follow: the system theme, the
//! panel, every keyboard, and screen text for megaLink. Up and Down move, Enter counts, Esc
//! twice quits.

use pupin_gfx::fb::Framebuffer;
use pupin_gfx::input::Keyboard;
use pupin_gfx::screen_text::ScreenText;
use pupin_gfx::ui::{self, Row, Tone};
use pupin_gfx::{Canvas, Key, theme};
use std::os::fd::AsRawFd;
use std::time::Instant;

const ITEMS: [&str; 3] = ["Apples", "Pears", "Plums"];

fn main() -> std::io::Result<()> {
    let theme = theme::system();
    let mut fb = Framebuffer::open()?;
    let mut kb = Keyboard::open()?;
    let mut text = ScreenText::from_env();
    let mut canvas = Canvas::new();
    let (mut sel, mut counts, mut last_esc) = (0usize, [0u32; 3], None::<Instant>);
    let mut dirty = true;
    loop {
        if dirty {
            canvas.clear(theme.bg);
            let rights: Vec<String> = counts.iter().map(|n| n.to_string()).collect();
            let rows: Vec<Row> = ITEMS.iter().zip(&rights).map(|(label, right)| Row { label, right, right_tone: Tone::Live }).collect();
            ui::chrome(&mut canvas, theme, &["Hello"], &[]);
            ui::page_list(&mut canvas, theme, &rows, sel);
            ui::hints(&mut canvas, theme, &[("ENT", "count"), ("ESC ESC", "quit")]);
            fb.present(&canvas)?;
            text.presented();
            dirty = false;
        }
        text.answer(|| canvas.text_dump(theme.sel_bg));
        let mut fds = vec![libc::pollfd { fd: kb.as_raw_fd(), events: libc::POLLIN, revents: 0 }];
        fds.extend(text.fd().map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 }));
        let wait = kb.repeat_at().map_or(-1, |t| t.saturating_duration_since(Instant::now()).as_micros().div_ceil(1000) as i32);
        // SAFETY: polling our own fds.
        unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, wait) };
        let now = Instant::now();
        for press in kb.read(now) {
            dirty = true;
            match press.key {
                Key::Up => sel = sel.checked_sub(1).unwrap_or(ITEMS.len() - 1),
                Key::Down => sel = (sel + 1) % ITEMS.len(),
                Key::Enter => counts[sel] += 1,
                Key::Esc if last_esc.is_some_and(|t| now.duration_since(t).as_millis() < 400) => return Ok(()),
                Key::Esc => last_esc = Some(now),
                _ => {}
            }
        }
    }
}
