/// Como `println!` pero sin entrar en pánico si cortan el pipe (`| head`).
macro_rules! outln {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout(), $($arg)*);
    }};
}

use anyhow::{Context, Result, bail};
use clap::Parser;
use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use dotsync::{Entry, Status, diff, fix, link, scan, summarize, unlink};
use ratatui::{
    DefaultTerminal, Frame,
    layout::{Constraint, Layout},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph},
};
use std::path::PathBuf;

/// Mirá y reparés los symlinks de tus dotfiles.
#[derive(Parser)]
#[command(version, about)]
struct Args {
    /// Repo de dotfiles (o variable DOTSYNC_REPO). Si no lo das, busca ~/dotfiles,
    /// ~/.dotfiles y ~/.config/dotstate/storage
    #[arg(long, env = "DOTSYNC_REPO")]
    repo: Option<PathBuf>,
    /// Subcarpeta del repo que refleja tu HOME (si el repo guarda todo bajo un prefijo)
    #[arg(long)]
    subdir: Option<PathBuf>,
    /// Carpeta destino (por defecto tu HOME)
    #[arg(long)]
    home: Option<PathBuf>,
    /// Sin TUI: resumen con conteos por estado, sin commitear y backups
    #[arg(long)]
    summary: bool,
    /// Sin TUI: enlaza lo que falta o está roto
    #[arg(long)]
    fix: bool,
    /// Con --fix: también reemplaza links ajenos y mueve conflictos a .dotsync-bak
    #[arg(long, requires = "fix")]
    force: bool,
    /// Sin TUI: imprime el estado y sale con código 1 si hay algo sin enlazar
    #[arg(long)]
    check: bool,
}

struct App {
    repo: PathBuf,
    home: PathBuf,
    entries: Vec<Entry>,
    state: ListState,
    msg: String,
    quit: bool,
}

impl App {
    fn refresh(&mut self) {
        match scan(&self.repo, &self.home) {
            Ok(e) => self.entries = e,
            Err(e) => self.msg = format!("error: {e}"),
        }
        let max = self.entries.len().saturating_sub(1);
        let i = self.state.selected().unwrap_or(0).min(max);
        self.state.select(if self.entries.is_empty() {
            None
        } else {
            Some(i)
        });
    }
    fn current(&self) -> Option<&Entry> {
        self.state.selected().and_then(|i| self.entries.get(i))
    }
    fn mv(&mut self, d: isize) {
        if !self.entries.is_empty() {
            let i = self.state.selected().unwrap_or(0) as isize + d;
            self.state
                .select(Some(i.clamp(0, self.entries.len() as isize - 1) as usize));
        }
    }
}

fn color(s: &Status) -> Color {
    match s {
        Status::Linked => Color::Green,
        Status::Missing => Color::Yellow,
        Status::Broken => Color::Red,
        Status::WrongLink => Color::Magenta,
        Status::Conflict => Color::LightRed,
    }
}

fn draw(f: &mut Frame, app: &mut App) {
    let [main, msg, help] = Layout::vertical([
        Constraint::Min(5),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(f.area());
    let bad = app.entries.iter().filter(|e| !e.status.is_ok()).count();
    let items: Vec<ListItem> = app
        .entries
        .iter()
        .map(|e| {
            ListItem::new(Line::from(vec![
                Span::styled(
                    format!("{:<10}", e.status.label()),
                    Style::new().fg(color(&e.status)),
                ),
                Span::raw(e.rel.display().to_string()),
                Span::styled(
                    if e.dirty { "  ●sin commit" } else { "" },
                    Style::new().fg(Color::Yellow),
                ),
            ]))
        })
        .collect();
    let list = List::new(items)
        .block(Block::new().borders(Borders::ALL).title(format!(
            " dotsync · {} · {} archivos · {} sin enlazar ",
            app.repo.display(),
            app.entries.len(),
            bad
        )))
        .highlight_style(Style::new().add_modifier(Modifier::REVERSED));
    f.render_stateful_widget(list, main, &mut app.state);
    f.render_widget(
        Paragraph::new(app.msg.as_str()).style(Style::new().fg(Color::Cyan)),
        msg,
    );
    f.render_widget(
        Paragraph::new(
            "j/k mover · l enlazar · u desenlazar · L enlazar todo · d diff · r recargar · q salir",
        )
        .style(Style::new().fg(Color::DarkGray)),
        help,
    );
}

fn run(term: &mut DefaultTerminal, mut app: App) -> Result<()> {
    while !app.quit {
        term.draw(|f| draw(f, &mut app))?;
        let Event::Key(k) = event::read()? else {
            continue;
        };
        if k.kind != KeyEventKind::Press {
            continue;
        }
        match k.code {
            KeyCode::Char('q') | KeyCode::Esc => app.quit = true,
            KeyCode::Char('j') | KeyCode::Down => app.mv(1),
            KeyCode::Char('k') | KeyCode::Up => app.mv(-1),
            KeyCode::Char('r') => {
                app.refresh();
                app.msg = "recargado".into();
            }
            KeyCode::Char('l') => {
                if let Some(e) = app.current().cloned() {
                    app.msg = match link(&e) {
                        Ok(()) => format!("enlazado {}", e.rel.display()),
                        Err(x) => format!("error: {x}"),
                    };
                    app.refresh();
                }
            }
            KeyCode::Char('u') => {
                if let Some(e) = app.current().cloned() {
                    app.msg = match unlink(&e) {
                        Ok(()) => format!("desenlazado {}", e.rel.display()),
                        Err(x) => format!("error: {x}"),
                    };
                    app.refresh();
                }
            }
            KeyCode::Char('L') => {
                let todo: Vec<Entry> = app
                    .entries
                    .iter()
                    .filter(|e| e.status == Status::Missing)
                    .cloned()
                    .collect();
                let n = todo.iter().filter(|e| link(e).is_ok()).count();
                app.msg = format!(
                    "{n} enlazados (solo los que faltaban; los conflictos se hacen con 'l')"
                );
                app.refresh();
            }
            KeyCode::Char('d') => {
                if let Some(e) = app.current() {
                    let d = diff(&app.repo, &e.rel);
                    app.msg = d
                        .lines()
                        .find(|l| l.starts_with("@@"))
                        .map_or("sin diff".to_string(), |l| l.to_string());
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Primer repo git que exista entre los lugares habituales.
fn detect_repo(home: &std::path::Path) -> Option<PathBuf> {
    [".dotfiles", "dotfiles", ".config/dotstate/storage"]
        .iter()
        .map(|d| home.join(d))
        .find(|p| p.join(".git").exists())
}

fn main() -> Result<()> {
    let args = Args::parse();
    let home = args
        .home
        .or_else(|| {
            std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(PathBuf::from)
        })
        .context("no pude determinar HOME, usá --home")?;
    let autodetected = args.repo.is_none();
    let root = match args.repo {
        Some(r) => r,
        None => detect_repo(&home).context(
            "no encontré tu repo de dotfiles. Pasalo con --repo RUTA (o exportá DOTSYNC_REPO). \
             Busqué ~/dotfiles, ~/.dotfiles y ~/.config/dotstate/storage",
        )?,
    };
    let repo = match &args.subdir {
        Some(s) => root.join(s),
        None => root,
    };
    let entries = scan(&repo, &home).with_context(|| format!("leyendo {}", repo.display()))?;

    if args.fix {
        if autodetected {
            bail!(
                "--fix modifica tu HOME: indicá el repo a propósito con --repo (autodetecté {})",
                repo.display()
            );
        }
        let r = fix(&entries, args.force);
        for p in &r.linked {
            outln!("enlazado   {}", p.display());
        }
        for p in &r.skipped {
            outln!("omitido    {}  (usá --force)", p.display());
        }
        for (p, e) in &r.errors {
            outln!("error      {}: {e}", p.display());
        }
        outln!(
            "{} enlazados, {} omitidos, {} errores",
            r.linked.len(),
            r.skipped.len(),
            r.errors.len()
        );
        if !r.errors.is_empty() || !r.skipped.is_empty() {
            std::process::exit(1);
        }
        return Ok(());
    }
    if args.summary {
        let s = summarize(&entries);
        outln!("RESUMEN  {}", repo.display());
        outln!(
            "{} archivos · {} enlazados · {} sin commitear",
            s.total,
            s.linked,
            s.dirty
        );
        outln!(
            "faltan {} · rotos {} · otro-link {} · conflictos {}",
            s.missing,
            s.broken,
            s.wrong_link,
            s.conflict
        );
        let bad: Vec<_> = entries.iter().filter(|e| !e.status.is_ok()).collect();
        if !bad.is_empty() {
            outln!("\nPROBLEMAS");
            for e in bad {
                outln!("  {:<10}{}", e.status.label(), e.rel.display());
            }
        }
        if !s.backups.is_empty() {
            outln!("\nBACKUPS .dotsync-bak");
            for b in &s.backups {
                outln!("  {}", b.display());
            }
        }
        return Ok(());
    }
    if args.check {
        let mut bad = 0;
        for e in &entries {
            if !e.status.is_ok() || e.dirty {
                outln!(
                    "{:<10}{}{}",
                    e.status.label(),
                    e.rel.display(),
                    if e.dirty { "  (sin commit)" } else { "" }
                );
            }
            if !e.status.is_ok() {
                bad += 1;
            }
        }
        outln!("{} archivos, {} sin enlazar", entries.len(), bad);
        if bad > 0 {
            std::process::exit(1);
        }
        return Ok(());
    }
    if entries.is_empty() {
        bail!("el repo {} no tiene archivos para enlazar", repo.display());
    }
    let mut state = ListState::default();
    state.select(Some(0));
    let app = App {
        repo,
        home,
        entries,
        state,
        msg: String::new(),
        quit: false,
    };
    let mut term = ratatui::init();
    let res = run(&mut term, app);
    ratatui::restore();
    res
}
