use ratatui::crossterm::event::{self, Event, KeyCode};
use ratatui::layout::{Alignment, Constraint, Layout};
use ratatui::widgets::{Block, List, ListState, Paragraph};
use ratatui::style::{Color, Modifier, Style};
use std::process::{Child, Command, Stdio};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;
use std::fs::{self};
use std::path::PathBuf;
use std::os::unix::process::CommandExt;
use rand::Rng;
use signal_hook::consts::{SIGHUP, SIGTERM};
use signal_hook::iterator::Signals;

#[derive(Clone)]
struct Song {
    title: String,
    id: String,
}
struct Theme {
    border: Color,
    title: Color,
    playing: Color,
    highlight_bg: Color,
    highlight_fg: Color,
    help: Color,
}
impl Default for Theme {
    fn default() -> Self {
        Self {
            border: Color::DarkGray,
            title: Color::Cyan,
            playing: Color::Green,
            highlight_bg: Color::Black,
            highlight_fg: Color::White,
            help: Color::DarkGray,
        }
    }
}
fn parse_color(name: &str) -> Option<Color> {
    let name = name.trim();

    if let Some(hex) = name.strip_prefix('#') {
        if hex.len() == 6 {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            return Some(Color::Rgb(r, g, b));
        }
        return None;
    }

    match name.to_lowercase().as_str() {
        "black" => Some(Color::Black),
        "red" => Some(Color::Red),
        "green" => Some(Color::Green),
        "yellow" => Some(Color::Yellow),
        "blue" => Some(Color::Blue),
        "magenta" => Some(Color::Magenta),
        "cyan" => Some(Color::Cyan),
        "white" => Some(Color::White),
        "gray" | "grey" => Some(Color::Gray),
        "darkgray" | "darkgrey" => Some(Color::DarkGray),
        _ => None,
    }
}
fn load_theme() -> Theme {
    let mut theme = Theme::default();
    let home = std::env::var("HOME").unwrap_or_default();
    let path = PathBuf::from(home).join(".config/music-player/config");
    let Ok(text) = fs::read_to_string(path) else {
        return theme;
    };

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, val)) = line.split_once('=') {
            if let Some(color) = parse_color(val) {
                match key.trim() {
                    "border" => theme.border = color,
                    "title" => theme.title = color,
                    "playing" => theme.playing = color,
                    "highlight_bg" => theme.highlight_bg = color,
                    "highlight_fg" => theme.highlight_fg = color,
                    "help" => theme.help = color,
                    _ => {}
                }
            }
        }
    }
    theme
}

fn kill_mpv() {
    let _ = Command::new("pkill")
        .args(["-f", "input-ipc-server=/tmp/music-player.sock"])
        .status();
}
struct Cleanup;
impl Drop for Cleanup {
    fn drop(&mut self) {
        kill_mpv();
    }
}

fn main() -> std::io::Result<()> {
    let _cleanup = Cleanup;
    let mut signals = Signals::new([SIGHUP, SIGTERM])?;
    std::thread::spawn(move || {
        if signals.forever().next().is_some() {
            let _ = kill_mpv();
        }
    });
    std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_secs(1));
        if std::fs::File::open("/dev/tty").is_err() {
            kill_mpv();
            std::process::exit(0);
        }
    });

    let mut songs = load_history();
    let mut selected = 0;
    let mut terminal = ratatui::init();
    let mut searching = false;
    let mut query = String::new();
    let mut list_state = ListState::default();
    let mut queue: Vec<Song> = Vec::new();
    let mut viewing_history = true;
    let mut playing: Option<usize> = None;
    let mut player: Option<Child> = None;
    let mut played: Vec<usize> = Vec::new();
    let mut repeat = false;
    let mut shuffle = false;
    let theme = load_theme();

    loop {
        let loop_value = if repeat { "inf" } else { "no" };
        let _ = send_mpv(&format!(
                "{{\"command\":[\"set_property\",\"loop-file\",\"{loop_value}\"]}}\n"
        ));
        let paused = mpv_get("pause").and_then(|v| v.as_bool()).unwrap_or(false);
        let position = mpv_get("time-pos").and_then(|v| v.as_f64());
        let duration = mpv_get("duration").and_then(|v| v.as_f64());
        // tui
        terminal.draw(|frame| {
            // grid
            let [top, middle, bottom] = Layout::vertical([
                Constraint::Length(3),
                Constraint::Min(0),
                Constraint::Length(1),
            ])
                .areas(frame.area());
            // header
            let status_block = Block::bordered()
                .title(" Music Player ")
                .title_style(Style::default().fg(theme.title).add_modifier(Modifier::BOLD))
                .border_style(Style::default().fg(theme.border));
            let inner_top = status_block.inner(top);
            frame.render_widget(status_block, top);
            let mut left_text = String::from(" Nothing is playing :(");
            let mut right_text = String::new();
            if let Some(i) = playing {
                let title = &queue[i].title;
                let state = if paused { "Paused" } else { "Playing" };
                match (position, duration) {
                    (Some(p), Some(d)) => {
                        left_text = format!(" {state}: {title}");
                        right_text = format!("{} / {} ", format_time(p), format_time(d));
                    }
                    _ => {
                        left_text = format!(" Loading: {title}");
                    }
                }
            }
            if repeat {
                right_text = format!("[loop] {right_text}");
            }
            if shuffle {
                right_text = format!("[shuffle] {right_text}");
            }
            if searching {
                left_text = format!(" Search: {query}");
                right_text.clear();
            }
            let right_width = right_text.chars().count() as u16;
            let [left_area, right_area] = Layout::horizontal([
                Constraint::Min(0),
                Constraint::Length(right_width),
            ])
                .areas(inner_top);
            frame.render_widget(Paragraph::new(left_text), left_area);
            frame.render_widget(
                Paragraph::new(right_text).alignment(Alignment::Right),
                right_area,
            );
            // song area
            let now_id = playing.map(|i| queue[i].id.as_str());
            let titles = songs.iter().map(|song| {
                let mark = if Some(song.id.as_str()) == now_id { "♪ " } else { "" };
                format!("{mark}{}", song.title)
            });
            let list_title = if songs.is_empty() {
                "songs (press 'f' to search)"
            } else {
                "songs"
            };
            let list = List::new(titles)
                .block(
                    Block::bordered()
                    .title(format!(" {list_title} "))
                    .title_style(Style::default().fg(theme.title).add_modifier(Modifier::BOLD))
                    .border_style(Style::default().fg(theme.border)),
                )
                .highlight_style(
                    Style::default()
                    .bg(theme.highlight_bg)
                    .fg(theme.highlight_fg)
                    .add_modifier(Modifier::BOLD),
                )
                .highlight_symbol(" > ");
            // select
            list_state.select(Some(selected));
            frame.render_stateful_widget(list, middle, &mut list_state);
            // help
            let help = Paragraph::new("enter play | space pause | < > prev/next | f search | r radio | h history | d delete (history) | l repeat | s shuffle | q quit")
                .style(Style::default().fg(theme.help))
                .centered();
            frame.render_widget(help, bottom);        
        })?;
        // key
        if event::poll(Duration::from_millis(200))? {
            if let Event::Key(key) = event::read()? {
                if searching {
                    match key.code {
                        KeyCode::Char(c) => query.push(c),
                        KeyCode::Esc => {
                            searching = false;
                            query.clear();
                        }
                        KeyCode::Backspace => {
                            query.pop();
                        }
                        KeyCode::Enter => {
                            let results = fetch_songs(&format!("ytsearch10:{query}"))?;
                            if !results.is_empty() {
                                songs = results;
                                selected = 0;
                            }
                            searching = false;
                        }
                        _ => {},
                    }
                } else {
                    match key.code {
                        KeyCode::Char('f') => {
                            searching = true;
                            query.clear();
                        }
                        KeyCode::Down 
                            if selected + 1 < songs.len() => { selected += 1 }
                        KeyCode::Up 
                            if selected > 0 => { selected -= 1 }
                        KeyCode::Char('q') => {
                            stop_song(&mut player)?;
                            break;
                            }
                        KeyCode::Char('h') => {
                            let results = load_history();
                            if !results.is_empty(){
                                songs = results;
                                selected = 0;
                                viewing_history = true;
                            }
                        }
                        KeyCode::Char('d') if viewing_history && !songs.is_empty() => {
                            delete_history(&songs[selected].id)?;
                            songs.remove(selected);
                            if selected > 0 && selected >= songs.len() {
                                selected -= 1;
                            }
                        }
                        KeyCode::Enter if !songs.is_empty() => {
                            playing = Some(selected);
                            queue = songs.clone();
                            stop_song(&mut player)?;
                            player = Some(play_song(&queue[selected])?);
                            viewing_history = false;
                            played.clear();
                        }

                        // MPV Related
                        KeyCode::Char('r') if !songs.is_empty() => {
                            let id = &songs[selected].id;
                            let url = format!("https://www.youtube.com/watch?v={id}&list=RD{id}&start_radio=1");
                            let results = fetch_songs(&url)?;
                            if !results.is_empty() {
                                songs = results;
                                selected = 0;
                                viewing_history = false;
                            }
                        }
                        KeyCode::Char(' ') => send_mpv("{\"command\":[\"cycle\",\"pause\"]}\n")?,
                        KeyCode::Right => send_mpv("{\"command\":[\"seek\", 5]}\n")?,
                        KeyCode::Left => send_mpv("{\"command\":[\"seek\", -5]}\n")?,
                        KeyCode::Char('l') => repeat = !repeat,
                        KeyCode::Char('s') => shuffle = !shuffle,
                        KeyCode::Char('>') => {
                            if let Some(i) = playing {
                                if let Some(n) = next_index(i, queue.len(), shuffle) {
                                    stop_song(&mut player)?;
                                    player = Some(play_song(&queue[n])?);
                                    playing = Some(n);
                                    played.push(i);
                                    if songs.get(n).is_some_and(|s| s.id == queue[n].id) {
                                        selected = n;
                                    }
                                }
                            }
                        }
                        KeyCode::Char('<') => {
                            if let Some(i) = playing {
                                if let Some(p) = played.pop().or_else(|| i.checked_sub(1)) {
                                    stop_song(&mut player)?;
                                    player = Some(play_song(&queue[p])?);
                                    playing = Some(p);
                                    if songs.get(p).is_some_and(|s| s.id == queue[p].id) {
                                        selected = p;
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        let mut finished = false;
        if let Some(child) = player.as_mut() {
            finished = child.try_wait()?.is_some();
        }
        if finished {
            if let Some(i) = playing {
                if let Some(n) = next_index(i, queue.len(), shuffle) {
                    player = Some(play_song(&queue[n])?);
                    playing = Some(n);
                    played.push(i);
                } else {
                    playing = None;
                }
            }
        }
    }
    ratatui::restore();
    Ok(())
}

fn send_mpv(message: &str) -> std::io::Result<()> {
    if let Ok(mut socket) = UnixStream::connect("/tmp/music-player.sock") {
        socket.write_all(message.as_bytes())?;
    }
    Ok(())
}

fn fetch_songs(target: &str) -> std::io::Result<Vec<Song>> {
    let output = Command::new("yt-dlp")
        .arg(target)
        .arg("--playlist-end")
        .arg("50")
        .arg("--flat-playlist")
        .arg("--print")
        .arg("%(title)s\t%(id)s")
        .output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let mut songs = Vec::new();
    for line in text.lines() {
        if let Some((title, id)) = line.split_once('\t') {
            songs.push(Song {
                title: String::from(title),
                id: String::from(id),
            });
        }
    }
    Ok(songs)
}

fn clean_title(raw: &str) -> String {
    let mut depth = 0;
    let mut kept = String::new();
    for c in raw.chars() {
        match c {
            '(' | '[' | '【' => depth += 1,
            ')' | ']' | '】' if depth > 0 => depth -= 1,
            _ if depth == 0 => kept.push(c),
            _ => {}
        }
    }
    let name = kept.split_once(" - ").map_or(kept.as_str(), |(_, song)| song);
    let name = name.split(" | ").next().unwrap_or(name);
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() { raw.to_string() } else { name }
}

fn play_song(song: &Song) -> std::io::Result<Child> {
    let url = format!("https://www.youtube.com/watch?v={}", song.id);
    let child = Command::new("mpv")
        .arg("--no-video")
        .arg("--no-terminal")
        .arg("--sub=no")
        .arg("--demuxer-max-bytes=4MiB")
        .arg("--demuxer-max-back-bytes=1MiB")
        .arg("--cache-secs=10")
        .arg("--input-ipc-server=/tmp/music-player.sock")
        .arg("--ytdl-format=bestaudio/best")
        .arg(format!("--force-media-title={}", clean_title(&song.title)))
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    save_history(song)?;
    Ok(child)
}

fn stop_song(player: &mut Option<Child>) -> std::io::Result<()> {
    if let Some(mut child) = player.take() {
        Command::new("kill")
            .args(["-KILL", "--", &format!("-{}", child.id())])
            .status()?;
        child.wait()?;
    }
    Ok(())
}

fn next_index(current: usize, len: usize, shuffle: bool) -> Option<usize> {
    if shuffle && len > 1 {
        let mut n = rand::rng().random_range(0..len - 1);
        if n >= current {
            n += 1;
        }
        Some(n)
    } else if current + 1 < len {
        Some(current + 1)
    } else {
        None
    }
}

fn history_path() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_default();
    PathBuf::from(home).join(".config/music-player/history.tsv")
}

fn save_history(song: &Song) -> std::io::Result<()> {
    let path = history_path();
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let existing = fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<&str> = existing
        .lines()
        .filter(|line| {
            line.split_once('\t')
                .map(|(_, id)| id != song.id)
                .unwrap_or(false)
        })
    .collect();
    let new_entry = format!("{}\t{}", song.title, song.id);
    lines.push(&new_entry);
    fs::write(path, lines.join("\n") + "\n")?;
    Ok(())
}

fn load_history() -> Vec<Song> {
    let text = fs::read_to_string(history_path()).unwrap_or_default();
    let mut songs = Vec::new();
    for line in text.lines().rev() {
        if let Some((title, id)) = line.split_once('\t') {
            songs.push(Song {
                title: String::from(title),
                id: String::from(id),
            });
        }
    }
    songs
}

fn delete_history(id: &str) -> std::io::Result<()> {
    let path = history_path();
    let existing = fs::read_to_string(&path).unwrap_or_default();
    let mut text = String::new();

    for line in existing.lines() {
        if let Some((_, line_id)) = line.split_once('\t') {
            if line_id != id {
                text.push_str(line);
                text.push('\n');
            }
        }
    }
    fs::write(path, text)
}

fn mpv_get(property: &str) -> Option<serde_json::Value> {
    let mut socket = UnixStream::connect("/tmp/music-player.sock").ok()?;
    socket.set_read_timeout(Some(Duration::from_millis(100))).ok()?;

    let message = format!("{{\"command\":[\"get_property\",\"{property}\"]}}\n");
    socket.write_all(message.as_bytes()).ok()?;

    for line in BufReader::new(socket).lines() {
        let reply: serde_json::Value = serde_json::from_str(&line.ok()?).ok()?;
        if reply.get("error").is_some() {
            return reply.get("data").cloned();
        }
    }
    None
}

fn format_time(seconds: f64) -> String {
    let s = seconds as u64;
    format!("{}:{:02}", s / 60, s % 60)
}
