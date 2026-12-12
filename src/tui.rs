//! Interactive terminal controls (raw mode) and the status line.

use std::io::{self, Write};
use std::time::{Duration, Instant};

use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use crossterm::tty::IsTty;

use crate::audio::player::PlayerControl;
use crate::cli::parse_duration;

/// Restores the terminal on drop, even on early return or panic.
struct RawMode;

impl RawMode {
    fn enable() -> Result<Self> {
        enable_raw_mode()?;
        Ok(RawMode)
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
    }
}

/// What a key press wants to do next.
enum Action {
    Continue,
    Quit,
}

/// Run the interactive control loop until playback finishes or the user quits.
pub fn run_control_loop(player: PlayerControl, peak_db: Option<f32>) -> Result<()> {
    let mut stdout = io::stdout();

    // Without a TTY (pipes, CI) there is nothing to read: just play to the end.
    if !io::stdin().is_tty() {
        while !player.is_finished() {
            std::thread::sleep(Duration::from_millis(100));
        }
        return Ok(());
    }

    let _raw = RawMode::enable()?;
    let mut input = String::new();
    let mut last_draw = Instant::now() - Duration::from_secs(1);

    loop {
        if player.is_finished() {
            draw_status(&mut stdout, &player, peak_db, &input)?;
            write!(stdout, "\r\nPlayback finished.\r\n")?;
            stdout.flush()?;
            break;
        }

        if event::poll(Duration::from_millis(50))? {
            if let Event::Key(key) = event::read()? {
                if key.kind != KeyEventKind::Press {
                    continue;
                }
                match handle_key(&player, key, &mut input) {
                    Action::Continue => {}
                    Action::Quit => {
                        write!(stdout, "\r\n")?;
                        stdout.flush()?;
                        break;
                    }
                }
            }
        }

        if last_draw.elapsed() >= Duration::from_millis(100) {
            draw_status(&mut stdout, &player, peak_db, &input)?;
            last_draw = Instant::now();
        }
    }

    Ok(())
}

fn handle_key(player: &PlayerControl, key: KeyEvent, input: &mut String) -> Action {
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);

    match key.code {
        KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => return Action::Quit,
        KeyCode::Char('q') if input.is_empty() => return Action::Quit,
        KeyCode::Esc => {
            if input.is_empty() {
                return Action::Quit;
            }
            input.clear();
        }
        KeyCode::Left => player.seek_relative(if shift { -30.0 } else { -5.0 }),
        KeyCode::Right => player.seek_relative(if shift { 30.0 } else { 5.0 }),
        KeyCode::Up => {
            player.adjust_volume_db(3.0);
        }
        KeyCode::Down => {
            player.adjust_volume_db(-3.0);
        }
        KeyCode::Char(' ') => {
            player.toggle_pause();
        }
        KeyCode::Enter => {
            if !input.is_empty() {
                match parse_duration(input) {
                    Ok(seconds) => player.seek(seconds),
                    Err(_) => log::warn!("ignoring invalid seek input: {input}"),
                }
                input.clear();
            }
        }
        KeyCode::Backspace => {
            input.pop();
        }
        KeyCode::Char(c) if c.is_ascii_digit() || c == ':' || c == '.' => input.push(c),
        _ => {}
    }

    Action::Continue
}

fn draw_status(
    out: &mut impl Write,
    player: &PlayerControl,
    peak_db: Option<f32>,
    input: &str,
) -> Result<()> {
    let icon = if player.is_paused() { "⏸" } else { "▶" };
    let position = format_time(player.position());
    let total = player
        .duration()
        .map(format_time)
        .unwrap_or_else(|| "--:--".to_string());

    let mut line = format!(
        "[{icon}] {position} / {total}  │  Vol: {:+.1} dB",
        player.volume_db()
    );
    if let Some(peak) = peak_db {
        line.push_str(&format!("  │  Peak: {peak:.1} dBFS"));
    }
    if !input.is_empty() {
        line.push_str(&format!("  │  Seek to: {input}_"));
    }

    // Overwrite the line in place and clear any leftover characters.
    write!(out, "\r\x1b[K{line}")?;
    out.flush()?;
    Ok(())
}

fn format_time(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!("{:02}:{:02}", total / 60, total % 60)
}

#[cfg(test)]
mod tests {
    use super::format_time;

    #[test]
    fn formats_time() {
        assert_eq!(format_time(0.0), "00:00");
        assert_eq!(format_time(90.0), "01:30");
        assert_eq!(format_time(3599.0), "59:59");
    }
}
