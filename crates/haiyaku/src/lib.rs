//! haiyaku (配役, "the cast") stores what happens to a book's characters as a log of events in SQLite, and
//! answers who they are and how they relate at the reader's cutoff: finished chapters, or finished block groups
//! at a precise tap in a single-chapter collection story with provisional data. Given a passage, it says which
//! of those characters the passage names. It opens no database of its own: every function that reads or writes
//! one takes the caller's [`rusqlite::Connection`], and its tables, all named `haiyaku_...`, live beside the
//! caller's own.

#[cfg(any(feature = "extract", feature = "collections"))]
pub mod book;
pub mod cast;
#[cfg(feature = "collections")]
pub mod collections;
mod error;
#[cfg(feature = "extract")]
pub mod extract;
pub mod fold;
#[cfg(feature = "extract")]
pub mod link;
#[cfg(feature = "extract")]
pub mod llm;
pub mod log;
pub mod lookup;
mod provisional;
pub mod store;
mod words;

pub use cast::{Scope, cast_at, cast_at_block, fold_series};
pub use error::{Error, Result};
pub use lookup::{LocatedMention, Mention, NamePart, TapMatches, characters_named, characters_named_at};
pub use store::{StoryAt, Tap, story_at};
