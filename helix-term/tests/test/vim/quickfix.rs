//! Hand-written tests of family `quickfix` (ticket 28): quickfix and location lists.
//!
//! Conformance cases are not written here: they are the files under
//! `conformance/cases/`, replayed by `conformance.rs`.

use super::files::{buffer, message, read, steps};
use super::*;

/// A directory of its own with the files `a.txt` (three lines), `b.txt`
/// (three lines), `sub/c.txt` (one line) and `.dot.txt` (one line).
fn files() -> anyhow::Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("a.txt"), "one two\nthree two two\nfour\n")?;
    std::fs::write(dir.path().join("b.txt"), "two b\nxx\nb Two\n")?;
    std::fs::create_dir(dir.path().join("sub"))?;
    std::fs::write(dir.path().join("sub/c.txt"), "sub two\n")?;
    std::fs::write(dir.path().join(".dot.txt"), "dot two\n")?;
    Ok(dir)
}

fn editing(dir: &tempfile::TempDir, name: &str) -> anyhow::Result<Application> {
    AppBuilder::new()
        .with_file(dir.path().join(name), None)
        .build()
}

/// The line and the byte column of the cursor, from 0.
fn cursor(app: &Application) -> (usize, usize) {
    let (view, doc) = helix_view::current_ref!(app.editor);
    let text = doc.text().slice(..);
    let pos = doc.selection(view.id).primary().cursor(text);
    let line = text.char_to_line(pos);
    (line, text.char_to_byte(pos) - text.line_to_byte(line))
}

/// The lines of the current buffer.
fn lines(app: &Application) -> Vec<String> {
    let doc = helix_view::doc!(app.editor);
    doc.text().lines().map(|line| line.to_string()).collect()
}

/// The entries of the quickfix list as the quickfix window lists them, the
/// files by their names only.
fn entries(app: &Application) -> Vec<String> {
    shown(app.editor.quickfix.stack.list())
}

/// The entries of the location list of the current window, as `entries`
/// gives those of the quickfix list.
fn location_entries(app: &Application) -> Vec<String> {
    let view = helix_view::view!(app.editor);
    let lists = view
        .location
        .and_then(|number| app.editor.locations.get(&number));
    shown(lists.and_then(|lists| lists.stack.list()))
}

fn shown(list: Option<&helix_view::quickfix::List>) -> Vec<String> {
    let Some(list) = list else {
        return Vec::new();
    };
    list.entries
        .iter()
        .map(|entry| {
            let name = entry.path.file_name().unwrap_or_default().to_string_lossy();
            entry.shown(&name)
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn vimgrep_searches_files_and_file_patterns() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, "b.txt")?;
    steps(
        &mut app,
        dir.path(),
        &[
            // `*` is any run of characters of one name, but no leading dot
            (":vimgrep /two/g {d}/*.txt<ret>", &|app, _| {
                assert_eq!(
                    entries(app),
                    [
                        "a.txt|1 col 5-8| one two",
                        "a.txt|2 col 7-10| three two two",
                        "a.txt|2 col 11-14| three two two",
                        "b.txt|1 col 1-4| two b",
                    ]
                );
                assert_eq!(message(app), "(1 of 4): one two");
                assert_eq!(buffer(app), ("a.txt".into(), false));
                assert_eq!(cursor(app), (0, 4));
            }),
            (":clast<ret>", &|app, _| {
                assert_eq!(message(app), "(4 of 4): two b");
                assert_eq!(buffer(app), ("b.txt".into(), false));
                assert_eq!(cursor(app), (0, 0));
            }),
            // `**` is any number of directories
            (":vimgrep /two/ {d}/**/*.txt<ret>", &|app, _| {
                assert_eq!(
                    entries(app),
                    [
                        "a.txt|1 col 5-8| one two",
                        "a.txt|2 col 7-10| three two two",
                        "b.txt|1 col 1-4| two b",
                        "c.txt|1 col 5-8| sub two",
                    ]
                );
            }),
            (
                ":vimgrep /two/ {d}/[bc].txt {d}/su?/c.txt<ret>",
                &|app, _| {
                    assert_eq!(
                        entries(app),
                        ["b.txt|1 col 1-4| two b", "c.txt|1 col 5-8| sub two"]
                    );
                },
            ),
            (":vimgrep /two/ {d}/.*.txt<ret>", &|app, _| {
                assert_eq!(entries(app), [".dot.txt|1 col 5-8| dot two"]);
            }),
            // the pattern is a Vim pattern, and `ignorecase` applies
            (":vimgrep /\\<lt>t\\w\\+ b$/ {d}/b.txt<ret>", &|app, _| {
                assert_eq!(entries(app), ["b.txt|1 col 1-6| two b"]);
            }),
            (
                ":set ignorecase<ret>:vimgrep /two/ {d}/b.txt<ret>",
                &|app, _| {
                    assert_eq!(
                        entries(app),
                        ["b.txt|1 col 1-4| two b", "b.txt|3 col 3-6| b Two"]
                    );
                },
            ),
            // a buffer is searched as it is, not as its file is
            (
                ":e {d}/b.txt<ret>ggOnew two<esc>:vimgrep /new/ %<ret>",
                &|app, _| {
                    assert_eq!(entries(app), ["b.txt|1 col 1-4| new two"]);
                },
            ),
            (":vimgrep /zzz/ {d}/*.txt<ret>", &|app, _| {
                assert_eq!(message(app), "E480: No match: zzz");
                assert_eq!(entries(app), Vec::<String>::new());
            }),
            (":vimgrep /two/ {d}/none<ret>", &|app, _| {
                assert!(
                    message(app).ends_with("E480: No match: two"),
                    "{}",
                    message(app)
                );
                assert!(
                    message(app).starts_with("Cannot open file"),
                    "{}",
                    message(app)
                );
            }),
            (":vimgrep /two/<ret>", &|app, _| {
                assert_eq!(message(app), "E683: File name missing or invalid pattern");
            }),
            (":vimgrep /two\\(/ %<ret>", &|app, _| {
                assert!(message(app).starts_with("E54"), "{}", message(app));
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn going_through_the_list_says_where_it_is_and_where_it_ends() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, "a.txt")?;
    steps(
        &mut app,
        dir.path(),
        &[
            (":cnext<ret>", &|app, _| {
                assert_eq!(message(app), "E42: No Errors");
            }),
            (":cc<ret>", &|app, _| {
                assert_eq!(message(app), "E42: No Errors")
            }),
            (":cfirst<ret>", &|app, _| {
                assert_eq!(message(app), "E42: No Errors")
            }),
            (":cnfile<ret>", &|app, _| {
                assert_eq!(message(app), "E42: No Errors")
            }),
            (":vimgrep /two/ {d}/a.txt {d}/b.txt<ret>", &|app, _| {
                assert_eq!(message(app), "(1 of 3): one two");
            }),
            (":cprevious<ret>", &|app, _| {
                assert_eq!(message(app), "E553: No more items");
                assert_eq!(cursor(app), (0, 4));
            }),
            (":cpfile<ret>", &|app, _| {
                assert_eq!(message(app), "E553: No more items");
            }),
            (":cnext<ret>", &|app, _| {
                assert_eq!(message(app), "(2 of 3): three two two");
            }),
            (":2cnext<ret>", &|app, _| {
                assert_eq!(message(app), "(3 of 3): two b");
                assert_eq!(buffer(app), ("b.txt".into(), false));
            }),
            (":cnext<ret>", &|app, _| {
                assert_eq!(message(app), "E553: No more items");
                assert_eq!(buffer(app), ("b.txt".into(), false));
            }),
            (":cnfile<ret>", &|app, _| {
                assert_eq!(message(app), "E553: No more items");
            }),
            (":cc 1<ret>", &|app, _| {
                assert_eq!(message(app), "(1 of 3): one two");
                assert_eq!(buffer(app), ("a.txt".into(), false));
            }),
            // an entry whose line was deleted says so
            ("jdd:cnext<ret>", &|app, _| {
                assert_eq!(message(app), "(2 of 3) (line deleted): three two two");
                assert_eq!(cursor(app), (1, 3));
            }),
            (":cnext x<ret>", &|app, _| {
                assert_eq!(message(app), "E488: Trailing characters: x");
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_buffer_is_in_the_way_of_an_entry_in_another_file_unless_hidden(
) -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, "a.txt")?;
    steps(
        &mut app,
        dir.path(),
        &[
            (
                ":set nohidden<ret>:vimgrep /two/ {d}/a.txt {d}/b.txt<ret>ix<esc>:cnfile<ret>",
                &|app, _| {
                    assert_eq!(
                        message(app),
                        "E37: No write since last change (add ! to override)"
                    );
                    assert_eq!(buffer(app), ("a.txt".into(), true));
                },
            ),
            (":cnfile!<ret>", &|app, _| {
                assert_eq!(message(app), "(3 of 3): two b");
                assert_eq!(buffer(app), ("b.txt".into(), false));
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn grep_searches_with_the_built_in_searcher() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, "b.txt")?;
    steps(
        &mut app,
        dir.path(),
        &[
            // a directory is searched with all below it, every match an
            // entry, and the first match is gone to
            (":grep two {d}/a.txt {d}/sub<ret>", &|app, _| {
                assert_eq!(
                    entries(app),
                    [
                        "a.txt|1 col 5| one two",
                        "a.txt|2 col 7| three two two",
                        "a.txt|2 col 11| three two two",
                        "c.txt|1 col 5| sub two",
                    ]
                );
                assert_eq!(message(app), "(1 of 4): one two");
                assert_eq!(buffer(app), ("a.txt".into(), false));
                assert_eq!(cursor(app), (0, 4));
            }),
            (":cnfile<ret>", &|app, _| {
                assert_eq!(buffer(app), ("c.txt".into(), false));
                assert_eq!(cursor(app), (0, 4));
            }),
            // the pattern is a regular expression of the searcher
            (":grep 't\\w+ b$' {d}/b.txt<ret>", &|app, _| {
                assert_eq!(entries(app), ["b.txt|1 col 1| two b"]);
            }),
            (":grep -i two {d}/b.txt<ret>", &|app, _| {
                assert_eq!(
                    entries(app),
                    ["b.txt|1 col 1| two b", "b.txt|3 col 3| b Two"]
                );
            }),
            (":grep -w tw {d}/b.txt<ret>", &|app, _| {
                assert_eq!(message(app), "E480: No match: tw");
                assert_eq!(entries(app), Vec::<String>::new());
            }),
            (":grep -F t.o {d}/b.txt<ret>", &|app, _| {
                assert_eq!(message(app), "E480: No match: t.o");
            }),
            (":grep \"one two\" {d}/a.txt<ret>", &|app, _| {
                assert_eq!(entries(app), ["a.txt|1 col 1| one two"]);
            }),
            // `!` makes the list and stays
            (":e {d}/b.txt<ret>:grep! three {d}/a.txt<ret>", &|app, _| {
                assert_eq!(entries(app), ["a.txt|2 col 1| three two two"]);
                assert_eq!(buffer(app), ("b.txt".into(), false));
            }),
            (":grepadd four {d}/a.txt<ret>", &|app, _| {
                assert_eq!(
                    entries(app),
                    ["a.txt|2 col 1| three two two", "a.txt|3 col 1| four"]
                );
                assert_eq!(buffer(app), ("a.txt".into(), false));
                assert_eq!(cursor(app), (1, 0));
            }),
            // a buffer is searched as it is, not as its file is
            ("ggOnew line<esc>:grep new {d}/a.txt<ret>", &|app, _| {
                assert_eq!(entries(app), ["a.txt|1 col 1| new line"]);
            }),
            (":grep<ret>", &|app, _| {
                assert_eq!(message(app), "E471: Argument required");
            }),
            (":grep --nope two<ret>", &|app, _| {
                assert_eq!(message(app), "E474: Invalid argument: --nope");
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn colder_cnewer_and_chistory_say_which_list_is_the_current_one() -> anyhow::Result<()> {
    let dir = files()?;
    let file = helix_stdx::path::get_relative_path(dir.path().join("a.txt"));
    let file = file.display();
    let mut app = editing(&dir, "a.txt")?;
    steps(
        &mut app,
        dir.path(),
        &[
            (":colder<ret>", &|app, _| {
                assert_eq!(message(app), "E380: At bottom of quickfix stack");
            }),
            (":chistory<ret>", &|app, _| {
                assert_eq!(message(app), "No entries");
            }),
            (
                ":vimgrep /two/g %<ret>:vimgrep /four/ %<ret>:colder<ret>",
                &|app, _| {
                    assert_eq!(
                        message(app),
                        format!("error list 1 of 2; 3 errors     :vimgrep /two/g {file}")
                    );
                    assert_eq!(entries(app).len(), 3);
                },
            ),
            (":colder<ret>", &|app, _| {
                assert_eq!(message(app), "E380: At bottom of quickfix stack");
                assert_eq!(entries(app).len(), 3);
            }),
            (":chistory<ret>", &|app, _| {
                assert_eq!(
                    message(app),
                    format!(
                        "> error list 1 of 2; 3 errors     :vimgrep /two/g {file}\n  \
                     error list 2 of 2; 1 errors     :vimgrep /four/ {file}"
                    )
                );
            }),
            (":cnewer<ret>", &|app, _| {
                assert_eq!(
                    message(app),
                    format!("error list 2 of 2; 1 errors     :vimgrep /four/ {file}")
                );
                assert_eq!(entries(app).len(), 1);
            }),
            (":cnewer<ret>", &|app, _| {
                assert_eq!(message(app), "E381: At top of quickfix stack");
            }),
            // a count that is too large goes as far as there are lists
            (":colder 5<ret>", &|app, _| {
                assert_eq!(message(app), "E380: At bottom of quickfix stack");
                assert_eq!(entries(app).len(), 3);
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_quickfix_window_lists_the_entries_and_takes_no_change() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, "a.txt")?;
    steps(
        &mut app,
        dir.path(),
        &[
            (":grep two {d}/b.txt {d}/sub<ret>:copen<ret>", &|app, d| {
                // the directory is not below the current one: the files
                // are shown with their whole paths
                let d = d.to_string_lossy();
                assert_eq!(
                    lines(app),
                    [
                        format!("{d}/b.txt|1 col 1| two b\n"),
                        format!("{d}/sub/c.txt|1 col 5| sub two\n"),
                        String::new(),
                    ]
                );
                assert_eq!(app.editor.tree.views().count(), 2);
            }),
            ("x", &|app, _| {
                assert_eq!(
                    message(app),
                    "E21: Cannot make changes, 'modifiable' is off"
                );
                assert_eq!(lines(app).len(), 3);
            }),
            // with no other window `<CR>` opens one above for the entry
            ("<C-w>oj<ret>", &|app, _| {
                assert_eq!(app.editor.tree.views().count(), 2);
                assert_eq!(buffer(app), ("c.txt".into(), false));
                assert_eq!(cursor(app), (0, 4));
                assert_eq!(message(app), "(2 of 2): sub two");
                let focus = app.editor.tree.focus;
                let first = app.editor.tree.views().next().map(|(view, _)| view.id);
                assert_eq!(first, Some(focus));
            }),
            (":cclose<ret>", &|app, _| {
                assert_eq!(app.editor.tree.views().count(), 1);
                assert_eq!(buffer(app), ("c.txt".into(), false));
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_keys_of_the_quickfix_list_say_what_their_commands_say() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, "a.txt")?;
    steps(
        &mut app,
        dir.path(),
        &[
            ("]q", &|app, _| assert_eq!(message(app), "E42: No Errors")),
            ("[Q", &|app, _| assert_eq!(message(app), "E42: No Errors")),
            ("]<C-q>", &|app, _| {
                assert_eq!(message(app), "E42: No Errors")
            }),
            (":vimgrep /two/g {d}/a.txt {d}/b.txt<ret>]q", &|app, _| {
                assert_eq!(message(app), "(2 of 4): three two two");
                assert_eq!(cursor(app), (1, 6));
            }),
            ("2]q", &|app, _| {
                assert_eq!(message(app), "(4 of 4): two b");
                assert_eq!(buffer(app), ("b.txt".into(), false));
            }),
            ("]q", &|app, _| {
                assert_eq!(message(app), "E553: No more items");
                assert_eq!(buffer(app), ("b.txt".into(), false));
            }),
            ("]<C-q>", &|app, _| {
                assert_eq!(message(app), "E553: No more items")
            }),
            ("[<C-q>", &|app, _| {
                assert_eq!(message(app), "(3 of 4): three two two");
                assert_eq!(cursor(app), (1, 10));
            }),
            ("[<C-q>", &|app, _| {
                assert_eq!(message(app), "E553: No more items")
            }),
            ("[Q", &|app, _| {
                assert_eq!(message(app), "(1 of 4): one two");
                assert_eq!(cursor(app), (0, 4));
            }),
            ("[q", &|app, _| {
                assert_eq!(message(app), "E553: No more items")
            }),
            ("]Q", &|app, _| assert_eq!(message(app), "(4 of 4): two b")),
            ("2[Q", &|app, _| {
                assert_eq!(message(app), "(2 of 4): three two two")
            }),
            ("3]Q", &|app, _| {
                assert_eq!(message(app), "(3 of 4): three two two")
            }),
            ("2[q", &|app, _| {
                assert_eq!(message(app), "(1 of 4): one two")
            }),
            ("]<C-q>", &|app, _| {
                assert_eq!(message(app), "(4 of 4): two b")
            }),
            // the keys of the location list have no list to go through
            ("]l", &|app, _| {
                assert_eq!(message(app), "E776: No location list")
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_keys_of_the_location_list_say_what_their_commands_say() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, "a.txt")?;
    steps(
        &mut app,
        dir.path(),
        &[
            ("]l", &|app, _| {
                assert_eq!(message(app), "E776: No location list")
            }),
            ("[l", &|app, _| {
                assert_eq!(message(app), "E776: No location list")
            }),
            ("]L", &|app, _| {
                assert_eq!(message(app), "E776: No location list")
            }),
            ("[L", &|app, _| {
                assert_eq!(message(app), "E776: No location list")
            }),
            ("]<C-l>", &|app, _| {
                assert_eq!(message(app), "E776: No location list")
            }),
            ("[<C-l>", &|app, _| {
                assert_eq!(message(app), "E776: No location list")
            }),
            (":lvimgrep /two/g {d}/a.txt {d}/b.txt<ret>]l", &|app, _| {
                assert_eq!(message(app), "(2 of 4): three two two");
                assert_eq!(cursor(app), (1, 6));
                // the quickfix list is another list
                assert_eq!(entries(app), Vec::<String>::new());
                assert_eq!(location_entries(app).len(), 4);
            }),
            ("2]l", &|app, _| {
                assert_eq!(message(app), "(4 of 4): two b");
                assert_eq!(buffer(app), ("b.txt".into(), false));
            }),
            ("]l", &|app, _| {
                assert_eq!(message(app), "E553: No more items")
            }),
            ("]<C-l>", &|app, _| {
                assert_eq!(message(app), "E553: No more items")
            }),
            ("[<C-l>", &|app, _| {
                assert_eq!(message(app), "(3 of 4): three two two");
                assert_eq!(cursor(app), (1, 10));
            }),
            ("[<C-l>", &|app, _| {
                assert_eq!(message(app), "E553: No more items")
            }),
            ("[L", &|app, _| {
                assert_eq!(message(app), "(1 of 4): one two")
            }),
            ("[l", &|app, _| {
                assert_eq!(message(app), "E553: No more items")
            }),
            ("]L", &|app, _| assert_eq!(message(app), "(4 of 4): two b")),
            ("2[L", &|app, _| {
                assert_eq!(message(app), "(2 of 4): three two two")
            }),
            ("3]L", &|app, _| {
                assert_eq!(message(app), "(3 of 4): three two two")
            }),
            ("2[l", &|app, _| {
                assert_eq!(message(app), "(1 of 4): one two")
            }),
            ("]<C-l>", &|app, _| {
                assert_eq!(message(app), "(4 of 4): two b")
            }),
            ("]q", &|app, _| assert_eq!(message(app), "E42: No Errors")),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_location_list_is_the_list_of_its_window() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, "a.txt")?;
    steps(
        &mut app,
        dir.path(),
        &[
            // what the commands say where the window has no location list
            (":lopen<ret>", &|app, _| {
                assert_eq!(message(app), "E776: No location list");
                assert_eq!(app.editor.tree.views().count(), 1);
            }),
            (":lwindow<ret>", &|app, _| {
                assert_eq!(message(app), "E776: No location list")
            }),
            (":lnext<ret>", &|app, _| {
                assert_eq!(message(app), "E776: No location list")
            }),
            (":lolder<ret>", &|app, _| {
                assert_eq!(message(app), "E776: No location list")
            }),
            (":ll<ret>", &|app, _| {
                assert_eq!(message(app), "E42: No Errors")
            }),
            (":lhistory<ret>", &|app, _| {
                assert_eq!(message(app), "No entries")
            }),
            (":lclose<ret>", &|app, _| assert_eq!(message(app), "")),
            (":ldo s/two/2/<ret>", &|app, _| {
                assert_eq!(message(app), "");
                assert_eq!(buffer(app), ("a.txt".into(), false));
            }),
            // `:lvimgrep` and `:lgrep` make the list of the current window
            (":lvimgrep /two/g {d}/*.txt<ret>", &|app, _| {
                assert_eq!(
                    location_entries(app),
                    [
                        "a.txt|1 col 5-8| one two",
                        "a.txt|2 col 7-10| three two two",
                        "a.txt|2 col 11-14| three two two",
                        "b.txt|1 col 1-4| two b",
                    ]
                );
                assert_eq!(message(app), "(1 of 4): one two");
                assert_eq!(entries(app), Vec::<String>::new());
            }),
            (":lgrep -i two {d}/b.txt<ret>", &|app, _| {
                assert_eq!(
                    location_entries(app),
                    ["b.txt|1 col 1| two b", "b.txt|3 col 3| b Two"]
                );
                assert_eq!(buffer(app), ("b.txt".into(), false));
                assert_eq!(entries(app), Vec::<String>::new());
            }),
            (":lgrepadd four {d}/a.txt<ret>", &|app, _| {
                assert_eq!(
                    location_entries(app),
                    [
                        "b.txt|1 col 1| two b",
                        "b.txt|3 col 3| b Two",
                        "a.txt|3 col 1| four"
                    ]
                );
            }),
            (":lvimgrepadd /one/ {d}/a.txt<ret>", &|app, _| {
                assert_eq!(location_entries(app).len(), 4);
            }),
            (":lhistory<ret>", &|app, d| {
                let d = d.to_string_lossy();
                assert_eq!(
                    message(app),
                    format!(
                        "  error list 1 of 2; 4 errors     :lvimgrep /two/g {d}/*.txt\n\
                         > error list 2 of 2; 4 errors     :lgrep -i two {d}/b.txt"
                    )
                );
            }),
            (":lolder<ret>", &|app, d| {
                let d = d.to_string_lossy();
                assert_eq!(
                    message(app),
                    format!("error list 1 of 2; 4 errors     :lvimgrep /two/g {d}/*.txt")
                );
            }),
            (":lolder<ret>", &|app, _| {
                assert_eq!(message(app), "E380: At bottom of quickfix stack")
            }),
            (":2lnewer<ret>", &|app, _| {
                assert_eq!(message(app), "E381: At top of quickfix stack");
                assert_eq!(location_entries(app).len(), 4);
            }),
            // a window that is split off has a copy of the lists, and a
            // new list is the list of its window only
            ("<C-w>s:lvimgrep /four/ {d}/a.txt<ret>", &|app, _| {
                assert_eq!(location_entries(app), ["a.txt|3 col 1-5| four"]);
            }),
            ("<C-w>j", &|app, _| {
                assert_eq!(location_entries(app).len(), 4);
            }),
            (":lnewer<ret>", &|app, _| {
                assert_eq!(message(app), "E381: At top of quickfix stack")
            }),
            // the window of the list is not the quickfix window
            (":lopen<ret>", &|app, _| {
                assert_eq!(app.editor.tree.views().count(), 3);
                assert_eq!(lines(app).len(), 5);
                assert!(app.editor.quickfix.window.is_none());
            }),
            ("x", &|app, _| {
                assert_eq!(
                    message(app),
                    "E21: Cannot make changes, 'modifiable' is off"
                );
            }),
            ("gg<ret>", &|app, _| {
                assert_eq!(message(app), "(1 of 4): two b");
                assert_eq!(buffer(app), ("b.txt".into(), false));
            }),
            (":lclose<ret>", &|app, _| {
                assert_eq!(app.editor.tree.views().count(), 2);
            }),
            // in the cmdline window the commands that leave it are refused
            ("q::lnext<ret>", &|app, _| {
                assert!(message(app).starts_with("E11:"), "{}", message(app));
            }),
        ],
        false,
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn cdo_and_cfdo_run_a_command_at_every_entry() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, "a.txt")?;
    steps(
        &mut app,
        dir.path(),
        &[
            // no list: nothing is done and nothing is said
            (":cdo s/two/2/<ret>", &|app, _| {
                assert_eq!(message(app), "");
                assert_eq!(buffer(app), ("a.txt".into(), false));
            }),
            (":vimgrep /two/g {d}/a.txt {d}/b.txt<ret>:cdo<ret>", &|app, _| {
                assert_eq!(message(app), "E471: Argument required");
            }),
            (":9cdo s/two/2/<ret>", &|app, _| {
                assert_eq!(message(app), "E16: Invalid range");
                assert_eq!(buffer(app), ("a.txt".into(), false));
            }),
            (":3cfdo s/two/2/<ret>", &|app, _| {
                assert_eq!(message(app), "E16: Invalid range");
            }),
            // the command and what follows a `|` run at every entry
            (":cdo s/two/2/ | update<ret>", &|app, d| {
                assert_eq!(buffer(app), ("b.txt".into(), false));
                assert_eq!(read(d, "a.txt"), "one 2\nthree 2 2\nfour\n");
                assert_eq!(read(d, "b.txt"), "2 b\nxx\nb Two\n");
            }),
            // what the command cannot do is said, and the next entry is
            // gone to
            (":cdo s/zzz/y/<ret>", &|app, _| {
                assert_eq!(message(app), "E486: Pattern not found: zzz");
                assert_eq!(buffer(app), ("b.txt".into(), false));
            }),
            (":cdo nosuchcommand<ret>", &|app, _| {
                assert_eq!(message(app), "E492: Not an editor command: nosuchcommand");
            }),
            // `:cfdo` goes to the first entry of every file
            (":cfdo normal! Ax<ret>", &|app, _| {
                assert_eq!(buffer(app), ("b.txt".into(), true));
                assert_eq!(lines(app)[0], "2 bx\n");
            }),
            (":bfirst<ret>", &|app, _| {
                assert_eq!(lines(app)[0], "one 2x\n");
                assert_eq!(lines(app)[1], "three 2 2\n");
            }),
            // with `hidden` off the changes of a buffer are in the way of
            // the next file, and of the whole command where the current
            // buffer has changes
            (":wall<ret>:set nohidden<ret>:cfdo normal! Ay<ret>", &|app, _| {
                assert_eq!(
                    message(app),
                    "E37: No write since last change (add ! to override)"
                );
                assert_eq!(buffer(app), ("a.txt".into(), true));
                assert_eq!(lines(app)[0], "one 2xy\n");
            }),
            (":cfdo normal! Az<ret>", &|app, _| {
                assert_eq!(
                    message(app),
                    "E37: No write since last change (add ! to override)"
                );
                assert_eq!(lines(app)[0], "one 2xy\n");
            }),
            (":cfdo! normal! Az<ret>", &|app, _| {
                assert_eq!(buffer(app), ("b.txt".into(), true));
                assert_eq!(lines(app)[0], "2 bxz\n");
            }),
            // `:ldo` and `:lfdo` are the same on the location list
            (
                ":wall<ret>:set hidden<ret>:lvimgrep /x/ {d}/a.txt {d}/b.txt<ret>:ldo normal! Aq<ret>",
                &|app, _| {
                    assert_eq!(buffer(app), ("b.txt".into(), true));
                    assert_eq!(lines(app)[0], "2 bxzq\n");
                    assert_eq!(lines(app)[1], "xxq\n");
                },
            ),
            (":lfdo normal! Ar<ret>:bfirst<ret>", &|app, _| {
                assert_eq!(lines(app)[0], "one 2xyzqr\n");
            }),
        ],
        false,
    )
    .await
}

/// `:make`, `errorformat`, `:cfile`, `:cgetfile`, `:cexpr` and their
/// relatives are Excluded (the spec, "Out of Scope"): vilix has no such
/// command and no such option.
#[tokio::test(flavor = "multi_thread")]
async fn the_commands_that_read_error_messages_are_no_commands() -> anyhow::Result<()> {
    let dir = files()?;
    let mut app = editing(&dir, "a.txt")?;
    let names = [
        "make",
        "lmake",
        "cfile",
        "lfile",
        "cgetfile",
        "lgetfile",
        "caddfile",
        "laddfile",
        "cexpr",
        "lexpr",
        "cgetexpr",
        "lgetexpr",
        "caddexpr",
        "laddexpr",
        "cbuffer",
        "lbuffer",
        "cgetbuffer",
        "lgetbuffer",
        "caddbuffer",
        "laddbuffer",
    ];
    let options = ["errorformat", "efm", "makeprg", "grepprg", "grepformat"];
    let no_command: &dyn Fn(&Application, &std::path::Path) = &|app, _| {
        let said = message(app);
        assert!(said.starts_with("E492: Not an editor command:"), "{said}");
        assert!(app.editor.quickfix.stack.lists().is_empty());
        assert!(app.editor.locations.is_empty());
    };
    let no_option: &dyn Fn(&Application, &std::path::Path) = &|app, _| {
        let said = message(app);
        assert!(said.starts_with("E518: Unknown option:"), "{said}");
    };
    let keys: Vec<(String, &dyn Fn(&Application, &std::path::Path))> = names
        .iter()
        .map(|name| (format!(":{name} x<ret>"), no_command))
        .chain(
            options
                .iter()
                .map(|option| (format!(":set {option}=x<ret>"), no_option)),
        )
        .collect();
    let all: Vec<(&str, &dyn Fn(&Application, &std::path::Path))> = keys
        .iter()
        .map(|(keys, check)| (keys.as_str(), *check))
        .collect();
    steps(&mut app, dir.path(), &all, false).await
}
