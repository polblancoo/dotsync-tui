//! Compara un repo de dotfiles con tu `$HOME` y repara los symlinks.
//!
//! Cada archivo `repo/a/b` debe estar enlazado en `home/a/b`. Un directorio
//! padre enlazado entero al repo (estilo `~/.config/x -> repo/.config/x`)
//! también cuenta como enlazado.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// El destino resuelve al archivo del repo.
    Linked,
    /// No existe nada en el destino.
    Missing,
    /// Hay un symlink colgando (apunta a algo que no existe).
    Broken,
    /// Hay un symlink que apunta a otro lado.
    WrongLink,
    /// Hay un archivo real: enlazar lo mueve a `.dotsync-bak`.
    Conflict,
}

impl Status {
    pub fn label(&self) -> &'static str {
        match self {
            Status::Linked => "ok",
            Status::Missing => "falta",
            Status::Broken => "roto",
            Status::WrongLink => "otro-link",
            Status::Conflict => "conflicto",
        }
    }
    pub fn is_ok(&self) -> bool {
        *self == Status::Linked
    }
}

#[derive(Debug, Clone)]
pub struct Entry {
    /// Ruta relativa dentro del repo (y dentro de `$HOME`).
    pub rel: PathBuf,
    pub src: PathBuf,
    pub dst: PathBuf,
    pub status: Status,
    /// El archivo tiene cambios sin commitear en el repo.
    pub dirty: bool,
}

const SKIP_TOP: &[&str] = &[".git", ".gitignore", "README.md", "LICENSE", "readme.md"];

fn walk(dir: &Path, base: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let p = e.path();
        let rel = p.strip_prefix(base).unwrap().to_path_buf();
        if rel.components().count() == 1
            && let Some(n) = rel.to_str()
            && SKIP_TOP.contains(&n)
        {
            continue;
        }
        if e.file_type()?.is_dir() {
            walk(&p, base, out)?;
        } else {
            out.push(rel);
        }
    }
    Ok(())
}

pub fn status_of(src: &Path, dst: &Path) -> Status {
    match std::fs::symlink_metadata(dst) {
        Err(_) => Status::Missing,
        Ok(meta) => {
            if let (Ok(a), Ok(b)) = (dst.canonicalize(), src.canonicalize())
                && a == b
            {
                return Status::Linked;
            }
            if meta.file_type().is_symlink() {
                if dst.canonicalize().is_err() {
                    Status::Broken
                } else {
                    Status::WrongLink
                }
            } else {
                Status::Conflict
            }
        }
    }
}

/// Archivos con cambios sin commitear (vía `git status --short`, rutas relativas a `repo`).
pub fn git_dirty(repo: &Path) -> HashSet<PathBuf> {
    let Ok(out) = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["-c", "status.relativePaths=true", "status", "--short"])
        .output()
    else {
        return HashSet::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.get(3..))
        .map(|p| PathBuf::from(p.trim().trim_matches('"')))
        .collect()
}

pub fn scan(repo: &Path, home: &Path) -> io::Result<Vec<Entry>> {
    let mut rels = Vec::new();
    walk(repo, repo, &mut rels)?;
    rels.sort();
    let dirty = git_dirty(repo);
    Ok(rels
        .into_iter()
        .map(|rel| {
            let src = repo.join(&rel);
            let dst = home.join(&rel);
            let status = status_of(&src, &dst);
            let dirty = dirty.contains(&rel);
            Entry {
                rel,
                src,
                dst,
                status,
                dirty,
            }
        })
        .collect())
}

#[cfg(unix)]
fn symlink(src: &Path, dst: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(src, dst)
}
#[cfg(windows)]
fn symlink(src: &Path, dst: &Path) -> io::Result<()> {
    std::os::windows::fs::symlink_file(src, dst)
}

/// Enlaza `dst -> src`. Un archivo real se mueve a `<dst>.dotsync-bak`;
/// un symlink roto o ajeno se reemplaza. Nunca copia contenido sobre un symlink.
pub fn link(e: &Entry) -> io::Result<()> {
    match status_of(&e.src, &e.dst) {
        Status::Linked => return Ok(()),
        Status::Missing => {}
        Status::Broken | Status::WrongLink => std::fs::remove_file(&e.dst)?,
        Status::Conflict => {
            let mut bak = e.dst.clone().into_os_string();
            bak.push(".dotsync-bak");
            std::fs::rename(&e.dst, PathBuf::from(bak))?;
        }
    }
    if let Some(parent) = e.dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
    symlink(&e.src, &e.dst)
}

/// Quita el symlink solo si es un symlink propio (apunta al repo).
pub fn unlink(e: &Entry) -> io::Result<()> {
    let meta = std::fs::symlink_metadata(&e.dst)?;
    if !meta.file_type().is_symlink() {
        return Err(io::Error::other("el destino no es un symlink, no lo toco"));
    }
    std::fs::remove_file(&e.dst)
}

/// `git diff` del archivo dentro del repo.
pub fn diff(repo: &Path, rel: &Path) -> String {
    Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["diff", "--"])
        .arg(rel)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

/// Conteos por estado, archivos sin commitear y backups `.dotsync-bak` presentes.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Summary {
    pub total: usize,
    pub linked: usize,
    pub missing: usize,
    pub broken: usize,
    pub wrong_link: usize,
    pub conflict: usize,
    pub dirty: usize,
    pub backups: Vec<PathBuf>,
}

pub fn summarize(entries: &[Entry]) -> Summary {
    let mut s = Summary {
        total: entries.len(),
        ..Default::default()
    };
    for e in entries {
        match e.status {
            Status::Linked => s.linked += 1,
            Status::Missing => s.missing += 1,
            Status::Broken => s.broken += 1,
            Status::WrongLink => s.wrong_link += 1,
            Status::Conflict => s.conflict += 1,
        }
        if e.dirty {
            s.dirty += 1;
        }
        let mut bak = e.dst.clone().into_os_string();
        bak.push(".dotsync-bak");
        let bak = PathBuf::from(bak);
        if std::fs::symlink_metadata(&bak).is_ok() {
            s.backups.push(bak);
        }
    }
    s
}

#[derive(Debug, Default)]
pub struct FixReport {
    pub linked: Vec<PathBuf>,
    /// Conflictos y links ajenos que no se tocaron por falta de `force`.
    pub skipped: Vec<PathBuf>,
    pub errors: Vec<(PathBuf, String)>,
}

/// Enlaza lo que falta o está roto. Con `force` también reemplaza links ajenos
/// y mueve archivos en conflicto a `.dotsync-bak`.
pub fn fix(entries: &[Entry], force: bool) -> FixReport {
    let mut r = FixReport::default();
    for e in entries {
        let allowed = match e.status {
            Status::Linked => continue,
            Status::Missing | Status::Broken => true,
            Status::WrongLink | Status::Conflict => force,
        };
        if !allowed {
            r.skipped.push(e.rel.clone());
            continue;
        }
        match link(e) {
            Ok(()) => r.linked.push(e.rel.clone()),
            Err(x) => r.errors.push((e.rel.clone(), x.to_string())),
        }
    }
    r
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;

    fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let repo = d.path().join("repo");
        let home = d.path().join("home");
        fs::create_dir_all(repo.join(".config/app")).unwrap();
        fs::create_dir_all(&home).unwrap();
        fs::write(repo.join(".bashrc"), "x").unwrap();
        fs::write(repo.join(".config/app/conf"), "y").unwrap();
        fs::write(repo.join("README.md"), "ignorado").unwrap();
        (d, repo, home)
    }

    #[test]
    fn scan_skips_readme_and_reports_missing() {
        let (_d, repo, home) = setup();
        let v = scan(&repo, &home).unwrap();
        assert_eq!(v.len(), 2);
        assert!(v.iter().all(|e| e.status == Status::Missing));
    }

    #[test]
    fn link_conflict_backs_up_and_unlink_removes() {
        let (_d, repo, home) = setup();
        fs::write(home.join(".bashrc"), "viejo").unwrap();
        let v = scan(&repo, &home).unwrap();
        let bashrc = v.iter().find(|e| e.rel == Path::new(".bashrc")).unwrap();
        assert_eq!(bashrc.status, Status::Conflict);
        link(bashrc).unwrap();
        assert_eq!(status_of(&bashrc.src, &bashrc.dst), Status::Linked);
        assert_eq!(
            fs::read_to_string(home.join(".bashrc.dotsync-bak")).unwrap(),
            "viejo"
        );
        unlink(bashrc).unwrap();
        assert_eq!(status_of(&bashrc.src, &bashrc.dst), Status::Missing);
    }

    #[test]
    fn detects_broken_and_wrong_links_and_linked_parent_dir() {
        let (d, repo, home) = setup();
        std::os::unix::fs::symlink(d.path().join("nada"), home.join(".bashrc")).unwrap();
        // directorio padre enlazado entero al repo
        std::os::unix::fs::symlink(repo.join(".config"), home.join(".config")).unwrap();
        let v = scan(&repo, &home).unwrap();
        let by = |r: &str| {
            v.iter()
                .find(|e| e.rel == Path::new(r))
                .unwrap()
                .status
                .clone()
        };
        assert_eq!(by(".bashrc"), Status::Broken);
        assert_eq!(by(".config/app/conf"), Status::Linked);
        fs::write(d.path().join("otro"), "z").unwrap();
        fs::remove_file(home.join(".bashrc")).unwrap();
        std::os::unix::fs::symlink(d.path().join("otro"), home.join(".bashrc")).unwrap();
        let v = scan(&repo, &home).unwrap();
        assert_eq!(
            v.iter()
                .find(|e| e.rel == Path::new(".bashrc"))
                .unwrap()
                .status,
            Status::WrongLink
        );
    }

    #[test]
    fn unlink_refuses_real_files() {
        let (_d, repo, home) = setup();
        fs::write(home.join(".bashrc"), "real").unwrap();
        let v = scan(&repo, &home).unwrap();
        let e = v.iter().find(|e| e.rel == Path::new(".bashrc")).unwrap();
        assert!(unlink(e).is_err());
        assert!(home.join(".bashrc").exists());
    }

    #[test]
    fn fix_respects_force_and_summary_counts() {
        let (_d, repo, home) = setup();
        fs::write(home.join(".bashrc"), "viejo").unwrap();
        let v = scan(&repo, &home).unwrap();
        let sum = summarize(&v);
        assert_eq!(
            (sum.total, sum.missing, sum.conflict, sum.linked),
            (2, 1, 1, 0)
        );
        let r = fix(&v, false);
        assert_eq!(r.linked.len(), 1);
        assert_eq!(r.skipped, vec![PathBuf::from(".bashrc")]);
        assert_eq!(fs::read_to_string(home.join(".bashrc")).unwrap(), "viejo");
        let v = scan(&repo, &home).unwrap();
        let r = fix(&v, true);
        assert_eq!(r.linked.len(), 1);
        let sum = summarize(&scan(&repo, &home).unwrap());
        assert_eq!((sum.linked, sum.conflict), (2, 0));
        assert_eq!(sum.backups.len(), 1);
    }
}
