//! Asking questions: in the terminal, from a list (tests) or not at all
//! (non-interactive: always the suggestion).

#[cfg(test)]
use std::collections::VecDeque;
use std::io::{BufRead, Write};

/// Answers questions.
pub trait Ask {
    /// Free text with a suggestion (empty input = suggestion).
    fn text(&mut self, question: &str, default: &str) -> String;
    /// Choice; returns the index.
    fn choose(&mut self, question: &str, options: &[&str], default: usize) -> usize;
    /// Yes/no.
    fn yes(&mut self, question: &str, default: bool) -> bool;
}

/// Non-interactive: always the suggestion.
#[derive(Debug, Default)]
pub struct Defaults;

impl Ask for Defaults {
    fn text(&mut self, _: &str, default: &str) -> String {
        default.to_owned()
    }
    fn choose(&mut self, _: &str, _: &[&str], default: usize) -> usize {
        default
    }
    fn yes(&mut self, _: &str, default: bool) -> bool {
        default
    }
}

/// Answers from a list (tests); empty = suggestion.
#[cfg(test)]
#[derive(Debug, Default)]
pub struct Scripted(pub VecDeque<String>);

#[cfg(test)]
impl Scripted {
    fn next(&mut self) -> String {
        self.0.pop_front().unwrap_or_default()
    }
}

#[cfg(test)]
impl Ask for Scripted {
    fn text(&mut self, _: &str, default: &str) -> String {
        let a = self.next();
        if a.is_empty() { default.to_owned() } else { a }
    }
    fn choose(&mut self, _: &str, options: &[&str], default: usize) -> usize {
        self.next()
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .filter(|i| *i < options.len())
            .unwrap_or(default)
    }
    fn yes(&mut self, _: &str, default: bool) -> bool {
        match self.next().to_ascii_lowercase().as_str() {
            "j" | "ja" | "y" | "yes" => true,
            "n" | "nein" | "no" => false,
            _ => default,
        }
    }
}

/// Asking in the terminal.
#[derive(Debug)]
pub struct Terminal {
    /// German?
    pub german: bool,
}

impl Terminal {
    fn line(&self) -> String {
        let mut s = String::new();
        let _ = std::io::stdin().lock().read_line(&mut s);
        s.trim().to_owned()
    }
}

impl Ask for Terminal {
    fn text(&mut self, question: &str, default: &str) -> String {
        if default.is_empty() {
            print!("{question}: ");
        } else {
            print!("{question} [{default}]: ");
        }
        let _ = std::io::stdout().flush();
        let a = self.line();
        if a.is_empty() { default.to_owned() } else { a }
    }

    fn choose(&mut self, question: &str, options: &[&str], default: usize) -> usize {
        println!("{question}");
        for (i, o) in options.iter().enumerate() {
            let mark = if i == default { "*" } else { " " };
            println!("  {mark}{}) {o}", i + 1);
        }
        loop {
            print!("> [{}]: ", default + 1);
            let _ = std::io::stdout().flush();
            let a = self.line();
            if a.is_empty() {
                return default;
            }
            match a.parse::<usize>() {
                Ok(n) if (1..=options.len()).contains(&n) => return n - 1,
                _ => println!(
                    "{}",
                    if self.german {
                        "Bitte eine Zahl aus der Liste eingeben."
                    } else {
                        "Please enter a number from the list."
                    }
                ),
            }
        }
    }

    fn yes(&mut self, question: &str, default: bool) -> bool {
        let hint = match (self.german, default) {
            (true, true) => "J/n",
            (true, false) => "j/N",
            (false, true) => "Y/n",
            (false, false) => "y/N",
        };
        print!("{question} [{hint}]: ");
        let _ = std::io::stdout().flush();
        match self.line().to_ascii_lowercase().as_str() {
            "" => default,
            "j" | "ja" | "y" | "yes" => true,
            _ => false,
        }
    }
}
