//! Optional development preview. No I/O on the render thread.
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Layout {
    pub cell: u16,
    pub gap: u16,
}

pub fn parse(text: &str) -> Option<Layout> {
    let mut ids = text.lines().filter(|l| l.trim() == "id: options");
    let id = ids.next()?;
    if ids.next().is_some() {
        return None;
    }
    let depth = id.len() - id.trim_start().len();
    let mut lines = text
        .lines()
        .skip_while(|l| l.trim() != "id: options")
        .skip(1)
        .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with("//"))
        .take_while(|l| l.len() - l.trim_start().len() >= depth);
    let layout = lines.find(|l| l.trim() == "layout:")?;
    if layout.len() - layout.trim_start().len() != depth {
        return None;
    }
    let (mut grid, mut cell, mut gap) = (false, None, None);
    for line in lines {
        if line.contains('\t') || line.len() - line.trim_start().len() != depth + 2 {
            return None;
        }
        let (key, value) = line.trim().split_once(':')?;
        let value = value.trim();
        match key {
            "type" if !grid && value == "grid" => grid = true,
            "cell-size" if cell.is_none() => {
                let mut parts = value.split_whitespace();
                let n = parts.next()?.parse::<u16>().ok()?;
                if parts.next()?.parse::<u16>().ok()? != n || parts.next().is_some() {
                    return None;
                }
                cell = Some(n)
            }
            "cell-spacing" if gap.is_none() => gap = Some(value.parse::<u16>().ok()?),
            _ => return None,
        }
    }
    let (cell, gap) = (cell?, gap?);
    (grid && (14..=21).contains(&cell) && gap <= 8 && 5 * cell + 4 * gap <= 108 && cell + gap <= 22)
        .then_some(Layout { cell, gap })
}

#[derive(Default)]
pub struct Preview(pub Option<Arc<AtomicU32>>);
impl Preview {
    pub fn watch(path: PathBuf) -> Self {
        let state = Arc::new(AtomicU32::new(0));
        let weak = Arc::downgrade(&state);
        let result = std::thread::Builder::new()
            .name("otui-preview".into())
            .spawn(move || {
                use std::io::Read;
                let mut previous = None;
                while weak.strong_count() > 0 {
                    let mut text = String::new();
                    if let Ok(file) = std::fs::File::open(&path)
                        && file.take(65537).read_to_string(&mut text).is_ok()
                        && text.len() <= 65536
                        && previous.as_ref() != Some(&text)
                    {
                        if let Some(Layout { cell, gap }) = parse(&text) {
                            let Some(slot) = weak.upgrade() else { break };
                            slot.store((cell as u32) << 16 | gap as u32, Ordering::Relaxed);
                        } else {
                            eprintln!(
                                "Invalid options grid in {}, keeping previous layout",
                                path.display()
                            );
                        }
                        previous = Some(text);
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
            });
        if result.is_err() {
            return Self::default();
        }
        Self(Some(state))
    }
    pub fn current(&self) -> Option<Layout> {
        let v = self.0.as_ref()?.load(Ordering::Relaxed);
        (v != 0).then_some(Layout {
            cell: (v >> 16) as u16,
            gap: v as u16,
        })
    }
}
pub struct Live(pub Preview);
impl Default for Live {
    fn default() -> Self {
        Self(
            std::env::var_os("OTERYN_LIVE_SIDEBAR")
                .filter(|_| cfg!(feature = "live-ui"))
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(Preview::watch)
                .unwrap_or_default(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SOURCE: &str =
        include_str!("../../../../../../apps/client/src/bevy_shell/game_ui/sidebar.otui");
    #[test]
    fn validates_grid() {
        assert_eq!(parse(SOURCE), Some(Layout { cell: 20, gap: 2 }));
        for bad in ["22 22", "17 16", "0 0", "65535 65535", "16", "16 16 16"] {
            assert!(
                parse(&SOURCE.replace("cell-size: 20 20", &format!("cell-size: {bad}"))).is_none()
            );
        }
    }
    #[test]
    fn real_file_reload() -> Result<(), Box<dyn std::error::Error>> {
        let path = std::env::temp_dir().join(format!("oteryn-preview-{}.otui", std::process::id()));
        let write = |s: &str| std::fs::write(&path, s);
        write(SOURCE)?;
        let preview = Preview::watch(path.clone());
        let wait = |cell| -> Result<(), String> {
            for _ in 0..60 {
                if preview.current() == Some(Layout { cell, gap: 2 }) {
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            Err(format!("layout did not switch to {cell}"))
        };
        wait(20)?;
        write("broken")?;
        std::thread::sleep(Duration::from_millis(550));
        wait(20)?;
        write(&SOURCE.replace("cell-size: 20 20", "cell-size: 16 16"))?;
        wait(16)?;
        write(SOURCE)?;
        wait(20)?;
        drop(preview);
        std::fs::remove_file(path)?;
        Ok(())
    }
}
