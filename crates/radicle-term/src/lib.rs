// Prevent use of `println!` and `print!` which panic on broken pipes.
// Use `crate::io::println` or `term::io::print` instead.
// See: https://github.com/rust-lang/rust/issues/62569
#![deny(clippy::print_stdout)]

pub mod ansi;
pub mod cell;
pub mod colors;
pub mod editor;
pub mod element;
pub mod format;
pub mod hstack;
pub mod io;
pub mod label;
pub mod spinner;
pub mod table;
pub mod textarea;
pub mod vstack;

use std::fmt;
use std::io::IsTerminal;

pub use ansi::Color;
pub use ansi::{Filled, Paint, Style, TerminalFile, paint};
pub use editor::Editor;
pub use element::{Constraint, Element, Line, Size};
pub use hstack::HStack;
pub use inquire::ui::Styled;
pub use io::*;
pub use label::{Label, label};
pub use spinner::{Spinner, spinner, spinner_to};
pub use table::{Table, TableOptions};
pub use textarea::{TextArea, textarea};
pub use vstack::{VStack, VStackOptions};

#[derive(Debug, PartialEq, Eq, Copy, Clone, Default)]
pub enum Interactive {
    Yes,
    #[default]
    No,
}

impl Interactive {
    pub fn new(term: impl IsTerminal) -> Self {
        Self::from(term.is_terminal())
    }

    #[must_use]
    pub fn yes(&self) -> bool {
        (*self).into()
    }

    #[must_use]
    pub fn no(&self) -> bool {
        !self.yes()
    }

    pub fn confirm(&self, prompt: impl fmt::Display) -> bool {
        if self.yes() { confirm(prompt) } else { true }
    }
}

impl From<Interactive> for bool {
    fn from(c: Interactive) -> Self {
        match c {
            Interactive::Yes => true,
            Interactive::No => false,
        }
    }
}

impl From<bool> for Interactive {
    fn from(b: bool) -> Self {
        if b { Interactive::Yes } else { Interactive::No }
    }
}

pub fn style<T>(item: T) -> Paint<T> {
    paint(item)
}
