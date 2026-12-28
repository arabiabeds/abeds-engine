//! Questions for an agent, and its answers.
//!
//! ```text
//! arbitration/llm-arbitration.md    what the agent has to know
//! arbitration/chunk-01.txt          the hotels that one agent looks at
//! arbitration/out/chunk-01.json     its answers, by the id of the hotel in the list
//! ```
//!
//! The steps can run again at any time. What has an answer is not asked again, and a new packet never gets the number of an
//! answered one, so that no answer is written over. A packet without an answer goes, because its hotels are in a new one.
//! Whoever wants to ask again deletes the file with the answer.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use abeds_db::{Error, Result};
use serde::de::DeserializeOwned;

use super::file::Listed;

/// One kind of packets.
pub(super) struct Packets {
    pub folder: &'static str,
    /// What the files are called, before their number.
    pub name: &'static str,
    /// How many hotels one agent looks at.
    pub size: usize,
    pub prompt: Prompt,
}

pub(super) struct Prompt {
    pub file: &'static str,
    pub text: &'static str,
}

impl Packets {
    /// Writes the packets into their folder below `work`, and says how many there are. Each question is about one hotel.
    pub fn write(&self, work: &Path, questions: &[String]) -> Result<usize> {
        let folder = work.join(self.folder);
        fs::create_dir_all(answers_in(&folder))?;
        fs::write(folder.join(self.prompt.file), self.prompt.text)?;
        let answered = Vec::from_iter(
            self.files(&answers_in(&folder), "json")?
                .into_iter()
                .map(|(number, _)| number),
        );
        for (number, file) in self.files(&folder, "txt")? {
            if number.is_some() && !answered.contains(&number) {
                fs::remove_file(file)?;
            }
        }
        let first = answered.last().copied().flatten().map_or(1, |last| last + 1);
        let packets = questions.chunks(self.size);
        let count = packets.len();
        for (number, questions) in (first..).zip(packets) {
            let file = folder.join(format!("{}-{number:02}.txt", self.name));
            fs::write(file, questions.concat())?;
        }
        Ok(count)
    }

    /// Everything that was answered. Of two answers about one hotel the later one counts.
    pub fn answers<T: DeserializeOwned>(&self, work: &Path) -> Result<BTreeMap<String, T>> {
        let mut answers = BTreeMap::new();
        for (_, file) in self.files(&answers_in(&work.join(self.folder)), "json")? {
            let some: serde_json::Result<BTreeMap<String, T>> = serde_json::from_slice(&fs::read(&file)?);
            answers.extend(some.map_err(|error| Error::msg(format!("{}: {error}", file.display())))?);
        }
        Ok(answers)
    }

    /// The files with this ending, in the order of their numbers. One that has another name has no number.
    fn files(&self, folder: &Path, ending: &str) -> Result<Vec<(Option<usize>, PathBuf)>> {
        let entries = match fs::read_dir(folder) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            entries => entries?,
        };
        let mut files = Vec::new();
        for entry in entries {
            let file = entry?.path();
            if file.extension().is_some_and(|of| of == ending) {
                files.push((self.number(&file), file));
            }
        }
        files.sort();
        Ok(files)
    }

    fn number(&self, file: &Path) -> Option<usize> {
        let name = file.file_stem()?.to_str()?;
        name.strip_prefix(self.name)?.strip_prefix('-')?.parse().ok()
    }
}

fn answers_in(folder: &Path) -> PathBuf {
    folder.join("out")
}

/// Where a hotel in the list is, for a question about it. An empty place would read like a zero.
pub(super) fn place(hotel: &Listed) -> String {
    match (hotel.lat, hotel.lon) {
        (Some(latitude), Some(longitude)) => format!("@{latitude},{longitude}"),
        _ => "@unknown".to_owned(),
    }
}

/// A value on one line, or a dash when there is none.
pub(super) fn line(text: &str) -> String {
    let line = Vec::from_iter(text.split_whitespace()).join(" ");
    if line.is_empty() { "-".to_owned() } else { line }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACKETS: Packets = Packets {
        folder: "questions",
        name: "part",
        size: 2,
        prompt: Prompt {
            file: "prompt.md",
            text: "Answer them.",
        },
    };

    #[test]
    fn no_answer_is_lost_when_the_questions_are_written_again() -> Result<()> {
        let work = tempfile::tempdir()?;
        let work = work.path();
        let folder = work.join(PACKETS.folder);
        let questions = ["a\n", "b\n", "c\n"].map(str::to_owned);
        let texts = || -> Result<Vec<String>> {
            let files = PACKETS.files(&folder, "txt")?;
            files.iter().map(|(_, file)| Ok(fs::read_to_string(file)?)).collect()
        };
        assert!(PACKETS.answers::<u8>(work)?.is_empty());
        assert_eq!(PACKETS.write(work, &questions)?, 2);
        assert_eq!(texts()?, ["a\nb\n", "c\n"]);

        fs::write(folder.join("notes.txt"), "mine")?;
        fs::write(folder.join("out/part-01.json"), r#"{"a": 1, "b": 2}"#)?;
        assert_eq!(PACKETS.write(work, &questions[2..])?, 1);
        assert_eq!(texts()?, ["mine", "a\nb\n", "c\n"]);
        assert!(folder.join("part-02.txt").exists() && folder.join("prompt.md").exists());

        fs::write(folder.join("out/part-10.json"), r#"{"b": 3}"#)?;
        fs::write(folder.join("out/part-9.json"), r#"{"b": 4, "c": 5}"#)?;
        let answers = [("a", 1), ("b", 3), ("c", 5)].map(|(id, answer)| (id.to_owned(), answer));
        assert_eq!(PACKETS.answers::<u8>(work)?, BTreeMap::from(answers));
        assert_eq!(PACKETS.write(work, &questions[..1])?, 1);
        assert!(folder.join("part-11.txt").exists());

        fs::write(folder.join("out/part-12.json"), "{")?;
        let refusal = PACKETS.answers::<u8>(work).unwrap_err().to_string();
        assert!(refusal.contains("part-12.json: EOF"), "{refusal}");
        Ok(())
    }
}
