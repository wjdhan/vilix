//! Hand-written tests of the vim engine, one file per key family: the same
//! families as `helix-term/src/vim/` and `conformance/cases/`.

use super::*;

mod access;
mod buffer_marks;
mod buffers;
mod changes;
mod cmdline;
mod completion;
mod cross;
mod debug;
mod engine;
mod ex;
mod files;
mod fold;
mod goto_file;
mod help;
mod indentation;
mod info;
mod inherited;
mod insert;
mod language;
mod leader;
mod lsp;
mod lsp_lists;
mod macros;
mod mapping;
mod marks;
mod misc;
mod motions;
mod operators;
mod options;
mod persist;
mod query_objects;
mod quickfix;
mod ranges;
mod registers;
mod repeat;
mod replace;
mod scroll;
mod search;
mod served;
mod settings;
#[cfg(unix)]
mod startup;
mod substitute;
mod surround;
mod tabs;
mod textobjects;
mod tutor;
mod visual;
mod visual_block;
mod windows;

/// The terminal skips updates to continuation cells of wide glyphs. The
/// test backend can still hold whatever was there in the previous frame.
fn screen_text(app: &Application) -> Vec<String> {
    use helix_core::unicode::{segmentation::UnicodeSegmentation, width::UnicodeWidthStr};

    app.screen()
        .iter()
        .map(|row| {
            let mut cells = row.graphemes(true);
            let mut text = String::new();
            while let Some(glyph) = cells.next() {
                text.push_str(glyph);
                for _ in 1..glyph.width() {
                    cells.next();
                }
            }
            text
        })
        .collect()
}
