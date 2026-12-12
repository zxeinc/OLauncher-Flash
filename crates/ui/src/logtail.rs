//! Инкрементальное чтение хвоста лога: при обновлении читаются только новые
//! байты, а не весь последний мегабайт заново.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const MAX_TAIL_BYTES: u64 = 512 * 1024;
/// Если лог вырос больше чем на 2 МБ между обновлениями, проще перечитать хвост.
const MAX_GROWTH_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Default)]
pub struct LogTail {
    path: PathBuf,
    offset: u64,
    /// Небайтовые данные незавершённой строки (UTF-8 может разрываться между чтениями).
    partial: Vec<u8>,
    /// После обрезанного начала хвоста пропускаем остаток строки до `\n`.
    discarding: bool,
}

pub struct TailUpdate {
    /// Нужно заменить старые строки, а не дописать новые.
    pub reset: bool,
    pub lines: Vec<String>,
}

impl LogTail {
    /// Читает новые строки. `force` заставляет перечитать хвост, даже если
    /// размер файла не изменился.
    pub fn read(&mut self, path: &Path, force: bool) -> std::io::Result<TailUpdate> {
        if self.path != path {
            self.path = path.to_path_buf();
            self.offset = 0;
            self.partial.clear();
            self.discarding = false;
        }
        let length = std::fs::metadata(path)?.len();
        let first_read = self.offset == 0;
        let grew_too_much = length
            .checked_sub(self.offset)
            .map(|grown| grown > MAX_GROWTH_BYTES)
            .unwrap_or(false);
        let reset =
            first_read || length < self.offset || grew_too_much || (force && length == self.offset);
        if length == self.offset && !force {
            return Ok(TailUpdate {
                reset: false,
                lines: Vec::new(),
            });
        }
        let start = if reset {
            length.saturating_sub(MAX_TAIL_BYTES)
        } else {
            self.offset
        };
        if reset {
            self.partial.clear();
            // Хвост мог начаться посреди строки — её остаток не показываем.
            self.discarding = start > 0;
        }
        let mut file = std::fs::File::open(path)?;
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        self.offset = start + bytes.len() as u64;

        if self.discarding {
            match bytes.iter().position(|byte| *byte == b'\n') {
                Some(position) => {
                    bytes.drain(..=position);
                    self.discarding = false;
                }
                None => {
                    // Вся прочитанная часть — продолжение обрезанной строки.
                    return Ok(TailUpdate {
                        reset,
                        lines: Vec::new(),
                    });
                }
            }
        } else if !self.partial.is_empty() {
            let mut combined = std::mem::take(&mut self.partial);
            combined.extend_from_slice(&bytes);
            bytes = combined;
        }

        let mut lines = Vec::new();
        let mut line_start = 0usize;
        for (index, byte) in bytes.iter().enumerate() {
            if *byte == b'\n' {
                lines.push(String::from_utf8_lossy(&bytes[line_start..index]).into_owned());
                line_start = index + 1;
            }
        }
        if line_start < bytes.len() {
            self.partial = bytes[line_start..].to_vec();
        } else {
            self.partial.clear();
        }
        Ok(TailUpdate { reset, lines })
    }

    /// Сбрасывает состояние после ошибки чтения.
    pub fn clear(&mut self) {
        self.offset = 0;
        self.partial.clear();
        self.discarding = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp_file(name: &str, text: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "okruga-logtail-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("latest.log");
        std::fs::write(&path, text).unwrap();
        (dir, path)
    }

    fn append(path: &Path, text: &str) {
        let mut file = std::fs::OpenOptions::new().append(true).open(path).unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    #[test]
    fn appends_only_new_lines() {
        let (dir, path) = temp_file("append", "one\ntwo\n");
        let mut tail = LogTail::default();
        let first = tail.read(&path, false).unwrap();
        assert!(first.reset);
        assert_eq!(first.lines, ["one", "two"]);

        let empty = tail.read(&path, false).unwrap();
        assert!(!empty.reset);
        assert!(empty.lines.is_empty());

        append(&path, "three\n");
        let next = tail.read(&path, false).unwrap();
        assert!(!next.reset);
        assert_eq!(next.lines, ["three"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn keeps_partial_line_until_newline() {
        let (dir, path) = temp_file("partial", "hello");
        let mut tail = LogTail::default();
        assert!(tail.read(&path, false).unwrap().lines.is_empty());

        append(&path, " world\nnext");
        let update = tail.read(&path, false).unwrap();
        assert_eq!(update.lines, ["hello world"]);
        append(&path, "\n");
        let update = tail.read(&path, false).unwrap();
        assert_eq!(update.lines, ["next"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn resets_after_truncate() {
        let (dir, path) = temp_file("truncate", "a\nb\nc\n");
        let mut tail = LogTail::default();
        tail.read(&path, false).unwrap();
        std::fs::write(&path, "new\n").unwrap();
        let update = tail.read(&path, false).unwrap();
        assert!(update.reset);
        assert_eq!(update.lines, ["new"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn keeps_utf8_across_chunk_boundaries() {
        let (dir, path) = temp_file("utf8", "начало\n");
        let mut tail = LogTail::default();
        let first = tail.read(&path, false).unwrap();
        assert_eq!(first.lines, ["начало"]);

        let word = "привет";
        let bytes = word.as_bytes();
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        file.write_all(&bytes[..1]).unwrap();
        drop(file);
        let middle = tail.read(&path, false).unwrap();
        assert!(middle.lines.is_empty());
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        file.write_all(&bytes[1..]).unwrap();
        file.write_all(b"\n").unwrap();
        drop(file);
        let end = tail.read(&path, false).unwrap();
        assert_eq!(end.lines, [word]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn reset_tail_drops_truncated_line_until_newline() {
        let (dir, path) = temp_file("truncated", "");
        let content = format!("{}\nnext\n", "x".repeat(MAX_TAIL_BYTES as usize + 5));
        std::fs::write(&path, content).unwrap();
        let mut tail = LogTail::default();
        let first = tail.read(&path, false).unwrap();
        assert!(first.reset);
        assert_eq!(first.lines, ["next"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn force_rereads_unchanged_tail() {
        let (dir, path) = temp_file("force", "one\ntwo\n");
        let mut tail = LogTail::default();
        tail.read(&path, false).unwrap();
        let forced = tail.read(&path, true).unwrap();
        assert!(forced.reset);
        assert_eq!(forced.lines, ["one", "two"]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
