//! Hand-written tests of family `cmdline` (ticket 23): command-line editing and the cmdline window.
//!
//! Conformance cases are not written here: they are the files under
//! `conformance/cases/`, replayed by `conformance.rs`. Here is what a Golden
//! cannot hold: typing that goes on after `CTRL-C`, the mouse, the listing of
//! `:history`, the match a search shows while it is typed, and completion:
//! the popup menu, the listing of `CTRL-D`, and the names of files and
//! buffers, which a Conformance case has none of; of the cmdline window the
//! command line `CTRL-C` gives back, and the errors of what it refuses.

use super::misc::Session;
use super::*;

fn text(app: &Application) -> String {
    helix_view::doc!(app.editor).text().to_string()
}

/// `CTRL-C` abandons a command line as `<Esc>` does, and the keys after it
/// are typed in Normal mode. No Golden can pin the keys after it: the Oracle
/// reads a `CTRL-C` fed to it as an interrupt and drops what was typed ahead.
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_c_abandons_the_command_line_and_typing_goes_on() -> anyhow::Result<()> {
    test(("#[o|]#ne two\n", ":s/one/X/<C-c>x", "#[n|]#e two\n")).await?;
    // an empty command line
    test(("#[o|]#ne two\n", ":<C-c>x", "#[n|]#e two\n")).await?;
    // with the cursor in the middle of the command line
    test((
        "#[o|]#ne two\n",
        ":s/one/X/<left><left><C-c>x",
        "#[n|]#e two\n",
    ))
    .await?;
    // the next command line is a new one
    test((
        "#[o|]#ne two\n",
        ":s/one/X/<C-c>:s/two/Y/<ret>",
        "#[o|]#ne Y\n",
    ))
    .await?;
    // a search: the cursor stays, and so does an Operator that waited for it
    test(("#[o|]#ne two\n", "/two<C-c>x", "#[n|]#e two\n")).await?;
    test(("one #[t|]#wo\n", "?one<C-c>x", "one #[w|]#o\n")).await?;
    test(("#[o|]#ne two\n", "d/two<C-c>x", "#[n|]#e two\n")).await?;
    // the command line of Visual mode: Visual mode is over
    test(("#[o|]#ne two\n", "vl:<C-c>x", "#[n|]#e two\n")).await?;
    Ok(())
}

/// `<LeftMouse>` in a command line puts its cursor on the character that was
/// clicked. The screen is 80 columns by 24 lines: the command line is the
/// last line, and its first character is in the column after the `:`.
#[tokio::test(flavor = "multi_thread")]
async fn a_click_places_the_cursor_of_the_command_line() -> anyhow::Result<()> {
    const ROW: u16 = 23;

    let mut session = Session::new("#[o|]#ne two\nthree four\n").await?;
    // `:s/one/abcd/`: the `b` is the ninth cell of the line
    session.keys(":s/one/abcd/").await?;
    session.click((ROW, 8)).await;
    session.keys("X<ret>").await?;
    assert_eq!(text(&session.app), "aXbcd two\nthree four\n");

    // on the first character, and on the `:` in front of it
    session.keys(":/aXbcd/one/").await?;
    session.click((ROW, 1)).await;
    session.keys("s<ret>").await?;
    assert_eq!(text(&session.app), "one two\nthree four\n");
    session.keys(":/one/1/").await?;
    session.click((ROW, 0)).await;
    session.keys("s<ret>").await?;
    assert_eq!(text(&session.app), "1 two\nthree four\n");

    // behind the line: after its last character
    session.keys(":s/1/one<home>").await?;
    session.click((ROW, 40)).await;
    session.keys("/<ret>").await?;
    assert_eq!(text(&session.app), "one two\nthree four\n");

    // a click on another line of the screen leaves the cursor where it is
    session.keys(":/one/2/<home>").await?;
    session.click((ROW - 1, 5)).await;
    session.click((3, 5)).await;
    session.keys("s<ret>").await?;
    assert_eq!(text(&session.app), "2 two\nthree four\n");

    // either cell of a wide character is that character
    session.keys(":s/2/\u{d55c}\u{ae00}/").await?;
    session.click((ROW, 8)).await;
    session.keys("X<ret>").await?;
    assert_eq!(text(&session.app), "\u{d55c}X\u{ae00} two\nthree four\n");
    session.keys("u:s/2/\u{d55c}\u{ae00}/").await?;
    session.click((ROW, 7)).await;
    session.keys("X<ret>").await?;
    assert_eq!(text(&session.app), "\u{d55c}X\u{ae00} two\nthree four\n");

    // a search
    session.keys("u/tree").await?;
    session.click((ROW, 2)).await;
    session.keys("h<ret>x").await?;
    assert_eq!(text(&session.app), "2 two\nhree four\n");
    session.end().await
}

/// The listing `:history` shows last.
fn listing(app: &Application) -> String {
    let info = app.editor.autoinfo.as_ref().expect("the listing");
    info.text
        .lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
}

/// `:history` lists the lines that were entered, each under the number it
/// was given, the newest marked `>`: the Ex lines, the search lines, and the
/// histories vilix has no lines for. The expected listings are the Oracle's.
#[tokio::test(flavor = "multi_thread")]
async fn history_lists_the_lines_that_were_entered() -> anyhow::Result<()> {
    let mut session = Session::new("#[o|]#ne two three\nfive\n").await?;
    // a line entered again moves to the end, under a new number
    session
        .keys(":s/one/1/<ret>:2<ret>:s/one/1/<ret>/two<ret>:history all<ret>")
        .await?;
    assert_eq!(
        listing(&session.app),
        [
            "      #  cmd history",
            "      2  2",
            "      3  s/one/1/",
            ">     4  history all",
            "      #  search history",
            "      2  one",
            ">     3  two",
            "      #  expr history",
            "      #  input history",
            "      #  debug history",
        ]
        .join("\n")
    );

    // a history by its name, by a begin of it and by its character
    for (line, heading) in [
        ("history cmd", "cmd"),
        ("his c", "cmd"),
        ("his :", "cmd"),
        ("history", "cmd"),
        ("his search", "search"),
        ("his s", "search"),
        ("his /", "search"),
        ("his ?", "search"),
        ("his e", "expr"),
        ("his =", "expr"),
        ("his i", "input"),
        ("his @", "input"),
        ("his d", "debug"),
        ("his <gt>", "debug"),
    ] {
        session.keys(&format!(":{line}<ret>")).await?;
        let listing = listing(&session.app);
        let line = line.replace("<gt>", ">");
        assert_eq!(
            listing.lines().next(),
            Some(format!("      #  {heading} history").as_str()),
            "{line}"
        );
        assert_eq!(listing.matches('#').count(), 1, "{line}");
    }
    session.end().await?;

    // the lines from one number to another; a negative number counts from
    // the newest line back
    let mut session = Session::new("#[o|]#ne two three\nfive\n").await?;
    // the search lines are numbered 2 to 5: the first one was entered again
    session
        .keys("/one<ret>/two<ret>/one<ret>/three<ret>/five<ret>")
        .await?;
    for (line, numbers) in [
        ("his / 3,4", vec![3, 4]),
        ("his s 4", vec![4]),
        ("his /4", vec![4]),
        ("his / 4,", vec![4, 5]),
        ("his / ,3", vec![2, 3]),
        ("his / 3 , 4", vec![3, 4]),
        ("his / -2,", vec![4, 5]),
        ("his / -2", vec![4]),
        ("his ? -1", vec![5]),
        ("his / -3,-2", vec![3, 4]),
        ("his / -100,2", vec![2]),
        ("his search", vec![2, 3, 4, 5]),
        ("his / 1", vec![]),
        ("his / 0", vec![]),
        ("his / 5,4", vec![]),
        ("his / 9,10", vec![]),
    ] {
        session.keys(&format!(":{line}<ret>")).await?;
        let listing = listing(&session.app);
        let listed: Vec<usize> = listing
            .lines()
            .skip(1)
            .map(|entry| {
                let number = entry.trim_start_matches('>').split_whitespace().next();
                number.unwrap().parse().unwrap()
            })
            .collect();
        assert_eq!(listed, numbers, "{line}: {listing}");
        assert_eq!(listing.contains('>'), numbers.contains(&5), "{line}");
    }

    // what the Oracle refuses
    for (line, message) in [
        ("his x", "E488: Trailing characters: x"),
        ("his cx", "E488: Trailing characters: cx"),
        ("his searchx", "E488: Trailing characters: searchx"),
        ("his : 1x", "E488: Trailing characters: x"),
        ("his : 1 2", "E488: Trailing characters: 2"),
        ("his : 1,2,3", "E488: Trailing characters: ,3"),
        ("his : ,", "E1510: Value too large: : ,"),
    ] {
        session.keys(&format!(":{line}<ret>")).await?;
        let (status, _) = session.app.editor.get_status().expect("a message");
        assert_eq!(status, message, "{line}");
    }
    session.end().await
}

/// While a search shows where its pattern matches (`incsearch`), `CTRL-R
/// CTRL-W` and its like take the text at the end of that match, and of the
/// word what is typed already is not inserted again. No Golden can pin it:
/// the Oracle shows no match while keys wait to be read, as they do when a
/// case is generated. The expected lines are the Oracle's for keys typed one
/// after another.
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_r_takes_the_text_at_the_end_of_the_match_a_search_shows() -> anyhow::Result<()> {
    const TEXT: &str = "one #[t|]#wo.three four\nfive six/seven-8 ~/x.txt\n";
    for (keys, line) in [
        // the match is the `t` of `three`
        ("/t<C-r><C-w>", "three"),
        ("/th<C-r><C-w>", "three"),
        ("/fi<C-r><C-w>", "five"),
        // the match ends in front of the `.`: the word after it
        ("/two<C-r><C-w>", "twothree"),
        ("/tw<C-r><C-w>", "two"),
        // behind the end of a line there is no word
        ("/four<C-r><C-w>", "four"),
        ("/four<C-r><C-a>", "four"),
        ("/four<C-r><C-l>", "fourone two.three four"),
        ("/fi<C-r><C-l>", "fifive six/seven-8 ~/x.txt"),
        ("/s<C-r><C-a>", "ssix/seven-8"),
        ("/si<C-r><C-f>", "sisix/seven-8"),
        ("?o<C-r><C-w>", "one"),
        // the next match
        ("/t<C-g><C-r><C-w>", "txt"),
        // no match: the cursor
        ("/zzz<C-r><C-w>", "zzztwo"),
        // an Ex line shows no match
        (":s/th<C-r><C-w>", "s/thtwo"),
    ] {
        let mut session = Session::new(TEXT).await?;
        // given up, the line is in its history
        session
            .keys(&format!("{keys}<esc>:history all<ret>"))
            .await?;
        let listing = listing(&session.app);
        // an entry is its mark, its number in six columns and two blanks
        let entered = listing.lines().any(|entry| entry.get(9..) == Some(line));
        assert!(entered, "{keys}: {listing}");
        session.end().await?;
    }
    Ok(())
}

/// `CTRL-C` gives up a command line that waits for the name of a register
/// or for a digraph, and a line given up so is in its history. No Golden
/// can pin it: the Oracle drops the keys typed after a `CTRL-C` fed to it.
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_c_gives_up_a_command_line_that_waits_for_a_register() -> anyhow::Result<()> {
    test(("#[o|]#ne two\n", ":s/one/X/<C-r><C-c>x", "#[n|]#e two\n")).await?;
    test((
        "#[o|]#ne two\n",
        ":s/one/X/<C-r><C-r><C-c>x",
        "#[n|]#e two\n",
    ))
    .await?;
    test(("#[o|]#ne two\n", ":s/one/X/<C-k><C-c>x", "#[n|]#e two\n")).await?;
    test(("#[o|]#ne two\n", ":s/one/X/<C-k>a<C-c>x", "#[n|]#e two\n")).await?;
    // the line is recalled
    test(("#[o|]#ne two\n", ":s/one/X/<C-c>:<up><ret>", "#[X|]# two\n")).await?;
    test((
        "#[o|]#ne two\n",
        ":s/one/X/<C-r><C-c>:<C-p><ret>",
        "#[X|]# two\n",
    ))
    .await?;
    test(("one #[t|]#wo\n", "/one<C-c>?<up><ret>x", "#[n|]#e two\n")).await?;
    Ok(())
}

/// An Ex line that no key was typed on is not in the history: the lines a
/// mapping enters are not recalled.
#[tokio::test(flavor = "multi_thread")]
async fn a_line_a_mapping_entered_is_not_in_the_history() -> anyhow::Result<()> {
    let mut session = Session::new("#[o|]#ne two\nthree\n").await?;
    session
        .keys(":nnoremap Q :s/one/1/<lt>CR<gt><ret>:2<ret>Q:history<ret>")
        .await?;
    assert_eq!(
        listing(&session.app),
        [
            "      #  cmd history",
            "      1  nnoremap Q :s/one/1/<CR>",
            "      2  2",
            ">     3  history",
        ]
        .join("\n")
    );
    session.end().await
}

/// The command line as the screen shows it: the last line.
fn command_line(app: &Application) -> String {
    let screen = app.screen();
    screen.last().expect("a screen").trim_end().to_string()
}

/// `<Tab>` completes the name of a command: the first match is inserted,
/// the next `<Tab>` inserts the next one, and after the last match the
/// command line is as it was typed. `<S-Tab>` goes the other way, and begins
/// with the last match.
#[tokio::test(flavor = "multi_thread")]
async fn tab_completes_the_name_of_a_command() -> anyhow::Result<()> {
    let mut session = Session::new("#[o|]#ne two\n").await?;
    session.keys(":setl<tab>").await?;
    assert_eq!(command_line(&session.app), ":setlocal");
    // one match: the next `<Tab>` leaves it
    session.keys("<tab>").await?;
    assert_eq!(command_line(&session.app), ":setlocal");
    // several: `:setfiletype`, `:setglobal`, `:setlocal`
    session.keys("<C-u>setf<C-u>set<tab>").await?;
    assert_eq!(command_line(&session.app), ":set");
    session.keys("<C-u>setg<C-u>bf<C-u>setf<tab>").await?;
    assert_eq!(command_line(&session.app), ":setfiletype");
    // after addresses
    session.keys("<C-u>2,3delm<tab> a").await?;
    assert_eq!(command_line(&session.app), ":2,3delmarks a");
    // after a `|`
    session.keys("<C-u>2|ret<tab>").await?;
    assert_eq!(command_line(&session.app), ":2|retab");
    // the matches in turn, then what was typed, then the first again
    session.keys("<C-u>redo<C-u>re<tab>").await?;
    let first = command_line(&session.app);
    assert_ne!(first, ":re");
    let mut seen = vec![first.clone()];
    loop {
        session.keys("<tab>").await?;
        let line = command_line(&session.app);
        if line == ":re" {
            break;
        }
        assert!(line.starts_with(":re"), "{line}");
        assert!(!seen.contains(&line), "{line} twice");
        seen.push(line);
    }
    assert!(seen.len() > 1, "{seen:?}");
    let mut sorted = seen.clone();
    sorted.sort();
    assert_eq!(seen, sorted);
    session.keys("<tab>").await?;
    assert_eq!(command_line(&session.app), first);
    // `<S-Tab>`: back to what was typed, then the last match
    session.keys("<S-tab>").await?;
    assert_eq!(command_line(&session.app), ":re");
    session.keys("<S-tab>").await?;
    assert_eq!(command_line(&session.app), *seen.last().unwrap());
    // and it begins with the last match
    session.keys("<esc>:re<S-tab>").await?;
    assert_eq!(command_line(&session.app), *seen.last().unwrap());
    session.keys("<esc>").await?;
    session.end().await
}

/// `<Tab>` after `:set` completes the name of an option, by its long or
/// its short name, after `no` and `inv` that of a boolean one, and after
/// `=` the value the option has. The expected lines are the Oracle's.
#[tokio::test(flavor = "multi_thread")]
async fn tab_completes_an_option() -> anyhow::Result<()> {
    let mut session = Session::new("#[o|]#ne two\n").await?;
    session.keys(":set sw=8 ts=8<ret>").await?;
    for (keys, line) in [
        (":set shiftw<tab>", ":set shiftwidth"),
        // `so`, `sts` and `sol` are short names
        ("<esc>:set so<tab>", ":set scrolloff"),
        ("<tab>", ":set softtabstop"),
        ("<tab>", ":set startofline"),
        ("<tab>", ":set so"),
        ("<tab>", ":set scrolloff"),
        ("<esc>:setlocal shi<S-tab>", ":setlocal shiftwidth"),
        ("<esc>:setg shi<tab>", ":setg shiftround"),
        ("<esc>:set nowra<tab>", ":set nowrap"),
        ("<tab>", ":set nowrapscan"),
        ("<tab>", ":set nowra"),
        ("<esc>:set invh<tab><tab>", ":set invhlsearch"),
        // `tabstop` is no boolean option
        ("<esc>:set nots<tab>", ":set nots"),
        ("<esc>:set sw=<tab>", ":set sw=8"),
        ("<esc>:set sw=3 ts=<tab>", ":set sw=3 ts=8"),
        ("<esc>:set sw+=<tab>", ":set sw+=8"),
        ("<esc>:set sw:<tab>", ":set sw:8"),
        (
            "<esc>:set fdo=<tab>",
            ":set fdo=block,hor,mark,percent,quickfix,search,tag,undo",
        ),
        // nothing to complete
        ("<esc>:set sw&<tab>", ":set sw&"),
        ("<esc>:set sw?<tab>", ":set sw?"),
        ("<esc>:set zzz<tab>", ":set zzz"),
        // `:set all`
        ("<esc>:set al<tab>", ":set all"),
    ] {
        session.keys(keys).await?;
        assert_eq!(command_line(&session.app), line, "{keys}");
    }
    // the value the option has now
    session.keys("<esc>:set sw=3<ret>:set sw=<tab>").await?;
    assert_eq!(command_line(&session.app), ":set sw=3");
    session.keys("<esc>").await?;
    session.end().await
}

/// A directory of a test whose path is short and of known characters,
/// whatever the temporary directory of the machine is called: these tests
/// type its path, read it back off a screen of 80 columns, and type parts of
/// the names of the files in it. It is a temporary directory, reached by a
/// symbolic link `/tmp/vx<process>-<count>`, a path that holds no letters
/// but `tmpvx`; the link goes when the directory does. Where no such link
/// can be made, it is the temporary directory itself.
struct Short {
    link: Option<std::path::PathBuf>,
    dir: tempfile::TempDir,
}

impl Short {
    fn new() -> anyhow::Result<Short> {
        let dir = tempfile::tempdir()?;
        let link = Short::link_to(dir.path());
        Ok(Short { link, dir })
    }

    #[cfg(unix)]
    fn link_to(dir: &std::path::Path) -> Option<std::path::PathBuf> {
        static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        loop {
            let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let link = std::path::PathBuf::from(format!("/tmp/vx{}-{count}", std::process::id()));
            match std::os::unix::fs::symlink(dir, &link) {
                Ok(()) => return Some(link),
                // what an earlier process of this number left behind
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(_) => return None,
            }
        }
    }

    #[cfg(not(unix))]
    fn link_to(_: &std::path::Path) -> Option<std::path::PathBuf> {
        None
    }

    /// The path the test types.
    fn path(&self) -> std::path::PathBuf {
        match &self.link {
            Some(link) => link.clone(),
            None => self.dir.path().canonicalize().unwrap(),
        }
    }
}

impl Drop for Short {
    fn drop(&mut self) {
        if let Some(link) = &self.link {
            let _ = std::fs::remove_file(link);
        }
    }
}

/// The widest path of a directory these tests complete names in: with it
/// the longest command line they type is not as wide as the screen of 80
/// columns, so all of it is shown.
const WIDEST_DIRECTORY: usize = 22;

/// The path of `dir`, a directory of a [`Short`] one, with a `/` after it.
/// The tests read the command line off a screen of 80 columns, so a path
/// that is too long for that fails here and says so: it is one only where
/// no link could be made in `/tmp` and the temporary directory has a long
/// path itself.
fn typed(dir: &std::path::Path) -> anyhow::Result<String> {
    let path = format!("{}/", dir.display());
    anyhow::ensure!(
        path.len() <= WIDEST_DIRECTORY,
        "the path {path} of the temporary directory is longer than {WIDEST_DIRECTORY} characters, \
         and no link to it could be made in /tmp: a command line with it does not fit the screen \
         of these tests"
    );
    Ok(path)
}

/// A directory with the files `alpha.txt`, `alpine.txt`, `beta.md`,
/// `.hidden`, `two words` and the directories `dir1` (with `inner.txt` and
/// `other.txt`) and `dir2` (empty), and its path with a `/` after it.
///
/// It is the directory `w` of a temporary directory that has nothing else
/// in it but the file `above.txt`: a test that lists the directory above
/// lists one it owns, not what the machine has in its `/tmp`.
fn directory() -> anyhow::Result<(Short, String)> {
    let root = Short::new()?;
    std::fs::write(root.path().join("above.txt"), "")?;
    let dir = root.path().join("w");
    std::fs::create_dir(&dir)?;
    for name in ["alpha.txt", "alpine.txt", "beta.md", ".hidden", "two words"] {
        std::fs::write(dir.join(name), "")?;
    }
    std::fs::create_dir(dir.join("dir1"))?;
    std::fs::create_dir(dir.join("dir2"))?;
    std::fs::write(dir.join("dir1/inner.txt"), "")?;
    std::fs::write(dir.join("dir1/other.txt"), "")?;
    let path = typed(&dir)?;
    Ok((root, path))
}

/// `<Tab>`, `<S-Tab>`, `CTRL-A` and `CTRL-L` complete the name of a file
/// after a command that takes one. No Conformance case has files. The
/// expected lines are the Oracle's in such a directory.
#[tokio::test(flavor = "multi_thread")]
async fn tab_completes_the_name_of_a_file() -> anyhow::Result<()> {
    let (_dir, d) = directory()?;
    let mut session = Session::new("#[o|]#ne two\n").await?;
    for (keys, line) in [
        (format!(":e {d}a<tab>"), format!(":e {d}alpha.txt")),
        ("<tab>".into(), format!(":e {d}alpine.txt")),
        ("<tab>".into(), format!(":e {d}a")),
        ("<tab>".into(), format!(":e {d}alpha.txt")),
        ("<S-tab>".into(), format!(":e {d}a")),
        ("<S-tab>".into(), format!(":e {d}alpine.txt")),
        // one match
        (format!("<esc>:e {d}b<tab>"), format!(":e {d}beta.md")),
        ("<tab>".into(), format!(":e {d}beta.md")),
        // none
        (format!("<esc>:e {d}zzz<tab>"), format!(":e {d}zzz")),
        (format!("<esc>:e {d}zzz<C-a>"), format!(":e {d}zzz")),
        (format!("<esc>:e {d}zzz<C-l>"), format!(":e {d}zzz")),
        // a directory ends in a `/`; a name that begins with a dot is
        // no match unless the dot is typed
        (
            format!("<esc>:w {d}<tab><tab><tab><tab>"),
            format!(":w {d}dir1/"),
        ),
        ("<tab><tab>".into(), format!(":w {d}two\\ words")),
        ("<tab>".into(), format!(":w {d}")),
        (format!("<esc>:r {d}.h<tab>"), format!(":r {d}.hidden")),
        (format!("<esc>:sp {d}dir1<tab>"), format!(":sp {d}dir1/")),
        ("<tab>".into(), format!(":sp {d}dir1/inner.txt")),
        // a command that takes a directory
        (format!("<esc>:cd {d}<tab>"), format!(":cd {d}dir1/")),
        ("<tab><tab>".into(), format!(":cd {d}")),
        // wildcards
        (format!("<esc>:e {d}*.md<tab>"), format!(":e {d}beta.md")),
        (
            format!("<esc>:e {d}al*t<tab><tab>"),
            format!(":e {d}alpine.txt"),
        ),
        (
            format!("<esc>:e {d}*/i<tab>"),
            format!(":e {d}dir1/inner.txt"),
        ),
        (
            format!("<esc>:e {d}two\\ <tab>"),
            format!(":e {d}two\\ words"),
        ),
        // `CTRL-A`: all matches
        (
            format!("<esc>:e {d}a<C-a>"),
            format!(":e {d}alpha.txt {d}alpine.txt"),
        ),
        (
            format!("<esc>:e {d}dir1/<tab><C-a>"),
            format!(":e {d}dir1/inner.txt {d}dir1/other.txt"),
        ),
        // `CTRL-L`: what all matches begin with; the only match
        (format!("<esc>:e {d}a<C-l>"), format!(":e {d}alp")),
        ("<C-l>".into(), format!(":e {d}alp")),
        (format!("<esc>:e {d}be<C-l>"), format!(":e {d}beta.md")),
        // the name in front of the cursor, in the middle of the line
        (
            format!("<esc>:e {d}be x<left><left><tab>"),
            format!(":e {d}beta.md x"),
        ),
        // after a `!`
        (format!("<esc>:w!{d}be<tab>"), format!(":w!{d}beta.md")),
    ] {
        session.keys(&keys).await?;
        assert_eq!(command_line(&session.app), line, "{keys}");
    }
    session.keys("<esc>").await?;
    session.end().await
}

/// The popup menu above the command line: its rows from the top down,
/// each with whether it is the selected one. The rows are looked for in the
/// column of the name that is completed, the last one on the command line.
fn popup(app: &Application) -> Vec<(String, bool)> {
    let screen = app.screen();
    let line = screen.last().unwrap().trim_end();
    // a column of the screen, not a byte of the line: a command line wider
    // than the screen begins with `…`
    let column = line
        .trim_end_matches('/')
        .rfind(['/', ' '])
        .map_or(1, |at| line[..at].chars().count() + 1);
    let plain = app.editor.theme.get("ui.menu");
    let selected = app.editor.theme.get("ui.menu.selected");
    let colours = |style: helix_view::graphics::Style| (style.fg, style.bg);
    let is = |x: usize, y: usize, style| {
        app.screen_style(x as u16, y as u16).map(colours) == Some(colours(style))
    };
    let in_menu = |x: usize, y: usize| is(x, y, plain) || is(x, y, selected);
    let mut rows = Vec::new();
    for (y, row) in screen.iter().enumerate().rev().skip(1) {
        // a blank is in front of the name
        if !in_menu(column - 1, y) || row.chars().nth(column - 1) != Some(' ') {
            break;
        }
        let name: String = row
            .chars()
            .enumerate()
            .skip(column)
            .take_while(|(x, _)| in_menu(*x, y))
            .map(|(_, c)| c)
            .collect();
        rows.push((name.trim_end().to_string(), is(column, y, selected)));
    }
    rows.reverse();
    rows
}

fn row(name: &str) -> (String, bool) {
    (name.to_string(), false)
}

fn selected(name: &str) -> (String, bool) {
    (name.to_string(), true)
}

/// The matches are shown in a popup menu above the command line, under
/// each other, the names of files without their directory and in the
/// column of the name on the command line; the selected one stands out.
/// `<Up>` lists the directory above and `<Down>` the selected directory.
#[tokio::test(flavor = "multi_thread")]
async fn the_matches_are_in_a_popup_menu() -> anyhow::Result<()> {
    let (dir, d) = directory()?;
    let mut session = Session::new("#[o|]#ne two\n").await?;
    session.keys(&format!(":e {d}a")).await?;
    assert_eq!(popup(&session.app), []);
    session.keys("<tab>").await?;
    assert_eq!(
        popup(&session.app),
        [selected("alpha.txt"), row("alpine.txt")]
    );
    session.keys("<tab>").await?;
    assert_eq!(
        popup(&session.app),
        [row("alpha.txt"), selected("alpine.txt")]
    );
    // what was typed: no match is selected
    session.keys("<tab>").await?;
    assert_eq!(popup(&session.app), [row("alpha.txt"), row("alpine.txt")]);
    // one match: no popup menu
    session.keys(&format!("<esc>:e {d}b<tab>")).await?;
    assert_eq!(popup(&session.app), []);
    // the names of options, under the name on the command line
    session.keys("<esc>:set sw=3 so<S-tab>").await?;
    assert_eq!(
        popup(&session.app),
        [
            row("scrolloff"),
            row("softtabstop"),
            selected("startofline")
        ]
    );
    // more matches than lines: the selected one is shown
    session.keys("<esc>:<S-tab>").await?;
    let shown = popup(&session.app);
    assert_eq!(shown.len(), 23);
    assert_eq!(shown.last(), Some(&selected("~")));
    session.keys("<tab><tab>").await?;
    let shown = popup(&session.app);
    assert_eq!(shown.len(), 23);
    assert_eq!(shown[0], selected("!"));
    // `<PageDown>` and `<PageUp>` go as many matches as the popup menu
    // shows, less two: 21 of the 23, as in the Oracle
    session.keys("<pagedown>").await?;
    assert_eq!(command_line(&session.app), format!(":{}", shown[21].0));
    session.keys("<pagedown><pageup>").await?;
    assert_eq!(command_line(&session.app), format!(":{}", shown[21].0));
    session.keys("<pageup><pageup>").await?;
    assert_eq!(command_line(&session.app), ":");

    // `<Down>` goes into the selected directory
    session.keys(&format!("<esc>:e {d}d<tab>")).await?;
    assert_eq!(command_line(&session.app), format!(":e {d}dir1/"));
    assert_eq!(popup(&session.app), [selected("dir1/"), row("dir2/")]);
    session.keys("<down>").await?;
    assert_eq!(command_line(&session.app), format!(":e {d}dir1/inner.txt"));
    assert_eq!(
        popup(&session.app),
        [selected("inner.txt"), row("other.txt")]
    );
    session.keys("<tab>").await?;
    assert_eq!(command_line(&session.app), format!(":e {d}dir1/other.txt"));
    // what was typed is the directory now
    session.keys("<tab>").await?;
    assert_eq!(command_line(&session.app), format!(":e {d}dir1/"));
    // `<Up>` lists the directory above
    session.keys("<up>").await?;
    assert_eq!(command_line(&session.app), format!(":e {d}alpha.txt"));
    assert_eq!(
        popup(&session.app),
        [
            selected("alpha.txt"),
            row("alpine.txt"),
            row("beta.md"),
            row("dir1/"),
            row("dir2/"),
            row("two words")
        ]
    );
    session.keys("<C-e>").await?;
    assert_eq!(command_line(&session.app), format!(":e {d}"));
    assert_eq!(popup(&session.app), []);
    // above a directory that has no name in what is typed: `../`
    session.keys(&format!("<C-u>e {d}dir1/../a<tab>")).await?;
    assert_eq!(
        command_line(&session.app),
        format!(":e {d}dir1/../alpha.txt")
    );
    session.keys("<up>").await?;
    let above = format!(":e {d}dir1/../../");
    assert!(command_line(&session.app).starts_with(&above));
    assert_ne!(popup(&session.app), []);
    // the directory above is the test's own: all of it is known
    assert_eq!(command_line(&session.app), format!("{above}above.txt"));
    assert_eq!(popup(&session.app), [selected("above.txt"), row("w/")]);
    // `<Down>` on a file: the popup menu goes, the command line stays, and
    // `<Up>` still lists the directory above
    session.keys(&format!("<esc>:e {d}a<tab><down>")).await?;
    assert_eq!(command_line(&session.app), format!(":e {d}alpha.txt"));
    assert_eq!(popup(&session.app), []);
    session.keys("<down>").await?;
    assert_eq!(command_line(&session.app), format!(":e {d}alpha.txt"));
    session.keys("<up>").await?;
    let above = format!(":e {}/", dir.path().display());
    assert!(command_line(&session.app).starts_with(&above));
    assert!(!command_line(&session.app).starts_with(&format!(":e {d}")));
    assert_eq!(command_line(&session.app), format!("{above}above.txt"));
    assert_eq!(popup(&session.app), [selected("above.txt"), row("w/")]);
    // so it is with a directory that has nothing in it
    session
        .keys(&format!("<esc>:e {d}d<tab><tab><down>"))
        .await?;
    assert_eq!(command_line(&session.app), format!(":e {d}dir2/"));
    assert_eq!(popup(&session.app), []);
    session.keys("<esc>").await?;
    session.end().await
}

/// The cells of the popup menu, in the row `above` rows over the command
/// line: the column of the first one and what they show.
fn menu_cells(app: &Application, above: usize) -> Option<(usize, String)> {
    let screen = app.screen();
    let y = screen.len() - 1 - above;
    let plain = app.editor.theme.get("ui.menu");
    let selected = app.editor.theme.get("ui.menu.selected");
    let colours = |style: helix_view::graphics::Style| (style.fg, style.bg);
    let in_menu = |x: usize| {
        let style = app.screen_style(x as u16, y as u16).map(colours);
        style == Some(colours(plain)) || style == Some(colours(selected))
    };
    let cells: Vec<char> = screen[y].chars().collect();
    let first = (0..cells.len()).find(|x| in_menu(*x))?;
    let shown = (first..cells.len()).take_while(|x| in_menu(*x));
    Some((first, shown.map(|x| cells[x]).collect()))
}

/// A directory under `root` whose path, typed after `:e `, ends in the
/// column `column` of the command line, with files of the names `names`.
fn directory_at(root: &std::path::Path, column: usize, names: &[&str]) -> anyhow::Result<String> {
    let root = format!("{}/", root.display());
    let free = column
        .checked_sub(":e ".len() + root.len() + 1)
        .filter(|free| *free > 0);
    let Some(free) = free else {
        anyhow::bail!(
            "the path {root} of the temporary directory is too long for column {column}, and no \
             link to it could be made in /tmp"
        );
    };
    let dir = format!("{root}{}/", "x".repeat(free));
    // one directory for a column, whatever names are asked for
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir)?;
    for name in names {
        std::fs::write(format!("{dir}{name}"), "")?;
    }
    Ok(dir)
}

/// The popup menu begins one cell left of the name on the command line and
/// is as wide as the widest match, a blank on either side, and no less than
/// 16 cells. Where the screen ends before that, the matches are cut there;
/// the popup menu only moves left to show 15 cells of them, and goes to the
/// left edge of the screen when a match is wider than the whole screen. The
/// expected cells are the Oracle's on a screen of 80 columns, in directories
/// that have nothing but the names given here.
#[tokio::test(flavor = "multi_thread")]
async fn the_popup_menu_stays_at_the_name_and_cuts_wide_matches() -> anyhow::Result<()> {
    let root = Short::new()?;
    let digits = |width: usize| "0123456789".repeat(9)[..width].to_string();
    let mut session = Session::new("#[o|]#ne two\n").await?;
    // (the column of the name, the width of the widest match) and, of the
    // row of that match and of the row of `aaa`: the first column and the
    // cells of the popup menu
    for (column, width, first, widest, aaa) in [
        // there is room: a blank on either side
        (
            30,
            20,
            29,
            format!(" {} ", digits(20)),
            format!(" aaa{}", " ".repeat(18)),
        ),
        // no narrower than 16 cells
        (
            39,
            3,
            38,
            format!(" 012{}", " ".repeat(12)),
            format!(" aaa{}", " ".repeat(12)),
        ),
        // the screen ends before the 16 cells do
        (
            69,
            3,
            68,
            format!(" 012{}", " ".repeat(8)),
            format!(" aaa{}", " ".repeat(8)),
        ),
        // a match that has no room is cut at the edge of the screen
        (
            30,
            81,
            29,
            format!(" {}", digits(50)),
            format!(" aaa{}", " ".repeat(47)),
        ),
        (
            64,
            20,
            63,
            format!(" {}", digits(16)),
            format!(" aaa{}", " ".repeat(13)),
        ),
        (
            64,
            81,
            63,
            format!(" {}", digits(16)),
            format!(" aaa{}", " ".repeat(13)),
        ),
        // less than 15 cells of it would be left: the popup menu moves left
        (
            70,
            20,
            64,
            format!(" {}", digits(15)),
            format!(" aaa{}", " ".repeat(12)),
        ),
        (
            70,
            80,
            64,
            format!(" {}", digits(15)),
            format!(" aaa{}", " ".repeat(12)),
        ),
        // a match of less than 15 cells is shown whole
        (
            70,
            12,
            67,
            format!(" {}", digits(12)),
            format!(" aaa{}", " ".repeat(9)),
        ),
        // and with a match wider than the screen it is at the left edge,
        // all of the screen but its last column
        (65, 81, 0, digits(79), format!("aaa{}", " ".repeat(76))),
        (70, 90, 0, digits(79), format!("aaa{}", " ".repeat(76))),
    ] {
        let long = digits(width);
        let d = directory_at(&root.path(), column, &[&long, "aaa", "bbb"])?;
        // `<S-Tab>` selects the last match, `bbb`: the command line stays
        // short of the edge of the screen
        session.keys(&format!(":e {d}<S-tab>")).await?;
        let case = format!("column {column}, width {width}");
        assert_eq!(command_line(&session.app), format!(":e {d}bbb"), "{case}");
        assert_eq!(command_line(&session.app).len(), column + 3, "{case}");
        assert_eq!(menu_cells(&session.app, 3), Some((first, widest)), "{case}");
        assert_eq!(menu_cells(&session.app, 2), Some((first, aaa)), "{case}");
        assert_eq!(menu_cells(&session.app, 4), None, "{case}");
        session.keys("<esc>").await?;
    }
    session.end().await
}

/// A command line wider than the screen shows its end, and the popup menu is
/// at the name as the screen shows it. The Oracle goes on in the next line of
/// the screen instead; vilix has one line for the command line.
#[tokio::test(flavor = "multi_thread")]
async fn the_popup_menu_follows_a_command_line_wider_than_the_screen() -> anyhow::Result<()> {
    let root = Short::new()?;
    let d = directory_at(&root.path(), 120, &["alpha.txt", "alpine.txt", "beta.md"])?;
    let mut session = Session::new("#[o|]#ne two\n").await?;
    session.keys(&format!(":e {d}a")).await?;
    let line = command_line(&session.app);
    assert!(
        line.starts_with(":\u{2026}") && line.ends_with("xx/a"),
        "{line}"
    );
    assert_eq!(popup(&session.app), []);
    session.keys("<tab>").await?;
    let line = command_line(&session.app);
    assert!(
        line.starts_with(":\u{2026}") && line.ends_with("xx/alpha.txt"),
        "{line}"
    );
    assert_eq!(
        popup(&session.app),
        [selected("alpha.txt"), row("alpine.txt")]
    );
    session.keys("<tab>").await?;
    let line = command_line(&session.app);
    assert!(line.ends_with("xx/alpine.txt"), "{line}");
    assert_eq!(
        popup(&session.app),
        [row("alpha.txt"), selected("alpine.txt")]
    );
    // the popup menu is one cell left of the name
    let name_at = line.chars().count() - "alpine.txt".len();
    let width = (80 - (name_at - 1)).min(16);
    assert_eq!(
        menu_cells(&session.app, 1),
        Some((name_at - 1, format!("{:width$}", " alpine.txt")))
    );
    session.keys("<esc>").await?;
    session.end().await
}

/// `CTRL-D` lists the matches and leaves the command line as it is: in
/// columns as wide as the longest name and two blanks, filled from the top
/// down. The next key takes the listing away. The expected listing is the
/// Oracle's.
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_d_lists_the_matches() -> anyhow::Result<()> {
    let dir = Short::new()?;
    for at in 1..=8 {
        std::fs::write(dir.path().join(format!("a-long-file-name-0{at}.txt")), "")?;
    }
    std::fs::create_dir(dir.path().join("a-dir"))?;
    let d = typed(&dir.path())?;
    let mut session = Session::new("#[o|]#ne two\n").await?;
    session.keys(&format!(":e {d}a<C-d>")).await?;
    assert_eq!(
        listing(&session.app),
        [
            "a-dir/                   a-long-file-name-03.txt  a-long-file-name-06.txt",
            "a-long-file-name-01.txt  a-long-file-name-04.txt  a-long-file-name-07.txt",
            "a-long-file-name-02.txt  a-long-file-name-05.txt  a-long-file-name-08.txt",
        ]
        .join("\n")
    );
    assert_eq!(command_line(&session.app), format!(":e {d}a"));
    assert!(session
        .app
        .screen()
        .iter()
        .any(|row| row.contains("a-long-file-name-07.txt")));
    // the next key takes the listing away, and `<Tab>` completes as ever
    session.keys("<tab>").await?;
    assert!(session.app.editor.autoinfo.is_none());
    assert_eq!(command_line(&session.app), format!(":e {d}a-dir/"));
    // the names of commands and of options
    session.keys("<esc>:set so<C-d>").await?;
    assert_eq!(
        listing(&session.app),
        "scrolloff    softtabstop  startofline"
    );
    session.keys("=5<ret>:delm<C-d>").await?;
    assert_eq!(session.app.editor.options.scrolloff, 5);
    assert_eq!(listing(&session.app), "delmarks");
    // no match: nothing is listed
    session.keys("<esc>:set zzz<C-d>").await?;
    assert!(session.app.editor.autoinfo.is_none());
    session.keys("<esc>").await?;
    session.end().await
}

/// Both keys keep completion active. CTRL-L keeps the original menu and
/// restarts its cycle; CTRL-D lists matches of the current text instead.
#[tokio::test(flavor = "multi_thread")]
async fn longest_and_list_in_active_completion() -> anyhow::Result<()> {
    let mut session = Session::new("#[o|]#ne\n").await?;
    session.keys(":set so<tab><tab><C-l>").await?;
    assert_eq!(command_line(&session.app), ":set softtabstop");
    assert!(!popup(&session.app).is_empty());
    session.keys("<tab>").await?;
    assert_eq!(command_line(&session.app), ":set scrolloff");
    session.keys("<esc>:set so<tab><tab><C-d>").await?;
    assert_eq!(command_line(&session.app), ":set softtabstop");
    assert!(popup(&session.app).is_empty());
    assert_eq!(listing(&session.app), "softtabstop");
    session.keys("<tab>").await?;
    assert_eq!(command_line(&session.app), ":set softtabstop");
    assert!(popup(&session.app).is_empty());
    assert_eq!(listing(&session.app), "softtabstop");
    session.keys("<esc>").await?;
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn completion_and_window_keys_from_a_register() -> anyhow::Result<()> {
    let mut session = Session::new("#[o|]#ne\n").await?;
    for (key, expected) in [
        ("a", ":set scrolloff softtabstop startofline"),
        ("d", ":set so"),
        ("z", ":set scrolloff"),
    ] {
        session
            .keys(&format!("i<C-v><C-{key}><esc>0\"ayl:set so<C-r>a"))
            .await?;
        assert_eq!(command_line(&session.app), expected, "CTRL-{key}");
        if key == "d" {
            assert!(listing(&session.app).contains("scrolloff"));
        }
        if key == "z" {
            assert!(!popup(&session.app).is_empty());
        }
        session.keys("<esc>").await?;
    }
    session.keys("i<C-v><C-f><esc>0\"ayl:set so<C-r>a").await?;
    assert!(session.app.editor.cmdwin.is_some());
    assert!(text(&session.app).ends_with("set so\n"));
    session.keys(":q<ret>").await?;
    session.end().await
}

/// `<Tab>` after a command that takes a buffer completes the name of a
/// buffer: one that begins with what is typed, or whose last part does,
/// and only if there is none such, one that has it anywhere. No Conformance
/// case has buffers with names. The expected lines are the Oracle's.
#[tokio::test(flavor = "multi_thread")]
async fn tab_completes_the_name_of_a_buffer() -> anyhow::Result<()> {
    let (_dir, d) = directory()?;
    let mut session = Session::new("#[o|]#ne two\n").await?;
    session
        .keys(&format!(
            ":e {d}alpha.txt<ret>:e {d}dir1/inner.txt<ret>:e {d}beta.md<ret>"
        ))
        .await?;
    // a buffer is named as `:ls` names it
    let name = |file: &str| {
        let path = std::path::PathBuf::from(format!("{d}{file}"));
        helix_stdx::path::get_relative_path(&path)
            .display()
            .to_string()
    };
    let (alpha, inner, beta) = (name("alpha.txt"), name("dir1/inner.txt"), name("beta.md"));
    for (keys, line) in [
        (":b inn<tab>", format!(":b {inner}")),
        ("<esc>:b al<tab>", format!(":b {alpha}")),
        // anywhere in the name
        ("<esc>:bd ner<tab>", format!(":bd {inner}")),
        ("<esc>:b eta.<C-l>", format!(":b {beta}")),
        // all of them, in the order of their numbers
        ("<esc>:b txt<C-a>", format!(":b {alpha} {inner}")),
        (
            "<esc>:b et<C-a><C-u>b .<tab><tab><tab>",
            format!(":b {beta}"),
        ),
        ("<esc>:b zzz<tab>", ":b zzz".to_string()),
    ] {
        session.keys(keys).await?;
        assert_eq!(command_line(&session.app), line, "{keys}");
    }
    session.keys("<esc>").await?;
    session.end().await
}

/// The keys of the popup menu: `CTRL-N`, `<Right>` and `<PageDown>` select
/// a match further on, `CTRL-P`, `<Left>` and `<PageUp>` one further back,
/// `CTRL-Y` keeps the selected match and `CTRL-E` puts back what was typed;
/// any other key takes the popup menu away and does what it does on any
/// command line. Without the popup menu `CTRL-N` and `CTRL-P` recall lines.
#[tokio::test(flavor = "multi_thread")]
async fn the_keys_of_the_popup_menu() -> anyhow::Result<()> {
    let mut session = Session::new("#[o|]#ne two\n").await?;
    for (keys, line) in [
        (":set so<tab>", ":set scrolloff"),
        ("<C-n>", ":set softtabstop"),
        ("<right>", ":set startofline"),
        ("<C-p>", ":set softtabstop"),
        ("<left>", ":set scrolloff"),
        ("<left>", ":set so"),
        ("<C-p>", ":set startofline"),
        ("<C-n>", ":set so"),
        ("<pagedown>", ":set scrolloff"),
        ("<pagedown>", ":set startofline"),
        ("<pagedown>", ":set so"),
        ("<pageup>", ":set startofline"),
        ("<pageup>", ":set scrolloff"),
        ("<pageup>", ":set so"),
        // `CTRL-E`: what was typed, and the popup menu is gone
        ("<tab><tab><C-e>", ":set so"),
        ("<C-e>x", ":set sox"),
        // `CTRL-Y`: the selected match stays
        ("<C-u>set so<tab><tab><C-y>", ":set softtabstop"),
        ("<tab>", ":set softtabstop"),
        // any other key: typed after the selected match
        ("<C-u>set so<tab>=", ":set scrolloff="),
        ("<tab>", ":set scrolloff=3"),
        ("<C-u>set so<tab><C-w>x", ":set x"),
        ("<C-u>set so<tab><C-b>x", ":xset scrolloff"),
        // `<Left>` and `<Right>` select only after a `<Tab>`: after
        // `<S-Tab>` alone they move the cursor
        ("<esc>:set so<S-tab><left>x", ":set startoflinxe"),
        ("<esc>:set so<S-tab><tab><left>", ":set startofline"),
        // `CTRL-A` after `no`: each match with it
        ("<esc>:set nowra<C-a>", ":set nowrap nowrapscan"),
        // `CTRL-A` in the popup menu: all matches of what was typed
        (
            "<esc>:set so<tab><tab><C-a>",
            ":set scrolloff softtabstop startofline",
        ),
    ] {
        session.keys(keys).await?;
        assert_eq!(command_line(&session.app), line, "{keys}");
    }
    // `<CR>` runs the line with the selected match on it
    session.keys("<C-u>set shi<tab><tab>=3<ret>").await?;
    assert_eq!(session.app.editor.options.shiftwidth, 3);
    session.keys(":set nowra<tab><tab><ret>").await?;
    assert!(!session.app.editor.options.wrapscan);
    assert!(session.app.editor.options.wrap);
    // `<Esc>` gives the command line up
    session.keys(":set nowra<tab><esc>x").await?;
    assert!(session.app.editor.options.wrap);
    assert_eq!(text(&session.app), "ne two\n");
    // with no popup menu `CTRL-P` recalls a line, and so do `<Up>` and
    // `<Down>` in a popup menu of names that are no files
    // (a line that was given up is in the history)
    session.keys(":<C-p>").await?;
    assert_eq!(command_line(&session.app), ":set nowrap");
    session.keys("<C-u>set so<tab><up>").await?;
    assert_eq!(command_line(&session.app), ":set scrolloff");
    session.keys("<C-u>set shi<tab><C-u>set sh<up>").await?;
    assert_eq!(command_line(&session.app), ":set shiftwidth=3");
    session.keys("<esc>").await?;
    session.end().await
}

/// Where nothing is completed the keys are typed characters: `<Tab>` a
/// tab, `<S-Tab>` its name, `CTRL-A`, `CTRL-D` and `CTRL-L` themselves; on
/// a search line always. A command inherited from Helix completes what
/// Helix completes for it.
#[tokio::test(flavor = "multi_thread")]
async fn a_completion_key_is_typed_where_nothing_is_completed() -> anyhow::Result<()> {
    test(("#[o|]#ne two\n", ":s/one/a<tab>b/<ret>", "#[a|]#\tb two\n")).await?;
    test((
        "#[o|]#ne two\n",
        ":s/one/<S-tab>/<ret>",
        "#[<|]#S-Tab> two\n",
    ))
    .await?;
    test(("#[o|]#ne two\n", ":s/one/<C-a>/<ret>", "#[\u{1}|]# two\n")).await?;
    test(("#[o|]#ne two\n", ":s/one/<C-d>/<ret>", "#[\u{4}|]# two\n")).await?;
    // (`CTRL-L` is typed unless the command shows the match of a pattern)
    test(("#[o|]#ne two\n", ":s/one/<C-l>/<ret>", " #[t|]#wo\n")).await?;
    test((
        "#[o|]#ne two\n",
        ":set nois<ret>:s/one/<C-l>/<ret>",
        "#[\u{c}|]# two\n",
    ))
    .await?;
    test((
        "#[o|]#ne two\n",
        ":1ma<tab> a<C-l><backspace><ret>'ax",
        "#[n|]#e two\n",
    ))
    .await?;
    // after a name that is no command nothing is typed
    test((
        "#[o|]#ne two\n",
        ":zzz a<tab><C-u>s/one/1/<ret>",
        "#[1|]# two\n",
    ))
    .await?;
    // a search line
    test(("#[o|]#ne\ttwo\n", "/<tab><ret>x", "one#[t|]#wo\n")).await?;
    test(("#[o|]#ne \u{1}two\n", "/<C-a><ret>x", "one #[t|]#wo\n")).await?;
    test(("#[o|]#ne \u{4}two\n", "/<C-d><ret>x", "one #[t|]#wo\n")).await?;
    test((
        "#[o|]#ne <S-Tab>two\n",
        "/<S-tab><ret>x",
        "one #[S|]#-Tab>two\n",
    ))
    .await?;

    let mut session = Session::new("#[o|]#ne two\n").await?;
    session.keys(":set-language rus<tab>").await?;
    assert_eq!(command_line(&session.app), ":set-language rust");
    session.keys("<esc>").await?;
    session.end().await
}

/// The error or the message the editor shows.
fn status(app: &Application) -> String {
    app.editor
        .get_status()
        .map(|(message, _)| message.to_string())
        .unwrap_or_default()
}

/// `CTRL-C` in the cmdline window puts the line under the cursor on the
/// command line, with the cursor of the command line in the column of the
/// cursor of the window, and the window is gone. No Golden holds a command
/// line, nor the keys after a `CTRL-C`. The lines are the Oracle's
/// (`getcmdline()` and `getcmdpos()` after the same keys).
#[tokio::test(flavor = "multi_thread")]
async fn ctrl_c_in_the_cmdline_window_gives_its_line_to_the_command_line() -> anyhow::Result<()> {
    let mut session = Session::new("#[o|]#ne two\nthree four\n").await?;
    // Normal mode: the cursor of the window is on the first character
    session.keys(":s/one/1/<ret>uq:k<C-c>").await?;
    assert_eq!(command_line(&session.app), ":s/one/1/");
    assert_eq!(session.app.editor.tree.views().count(), 1);
    // what is typed goes in front of the line
    session.keys("1<ret>").await?;
    assert_eq!(text(&session.app), "1 two\nthree four\n");

    // in a column of the line
    session.keys("uq:kkfn<C-c>").await?;
    assert_eq!(command_line(&session.app), ":s/one/1/");
    // what is before the cursor goes; the rest would be `:next /1/`
    session.keys("<C-u>").await?;
    assert_eq!(command_line(&session.app), ":ne/1/");
    session.keys("<C-e><C-u>s/two/2/<ret>").await?;
    assert_eq!(text(&session.app), "one 2\nthree four\n");

    // Insert mode, and a line that was typed in the window
    session.keys("uq:is/two/22<C-c>").await?;
    assert_eq!(command_line(&session.app), ":s/two/22");
    session.keys("/<ret>").await?;
    assert_eq!(text(&session.app), "one 22\nthree four\n");

    // Per-key Oracle probe: CTRL-C returns to `:2`; a separately typed
    // CR is not discarded as unread input by the interrupt.
    session.keys("ggq:i2<C-c>").await?;
    assert_eq!(command_line(&session.app), ":2");
    session.keys("<ret>").await?;
    let editor = &session.app.editor;
    let (view, doc) = helix_view::current_ref!(editor);
    let pos = doc
        .selection(view.id)
        .primary()
        .cursor(doc.text().slice(..));
    assert_eq!(doc.text().char_to_line(pos), 1);
    assert_eq!(editor.mode(), helix_view::document::Mode::Normal);
    assert_eq!(
        editor.registers.content(Some(':'), editor).unwrap().text,
        "2"
    );

    // a second `CTRL-C` gives the command line up
    session.keys("uq:k<C-c><C-c>x").await?;
    assert_eq!(text(&session.app), "ne two\nthree four\n");

    // the window of the searches gives a search line back
    session.keys("u/four<ret>ggq/k<C-c>").await?;
    assert_eq!(command_line(&session.app), "/four");
    session.keys("<ret>x").await?;
    assert_eq!(text(&session.app), "one two\nthree our\n");

    // `CTRL-F` and back: the command line is as it was
    session.keys("ugg:s/one/3<left><C-f><C-c>").await?;
    assert_eq!(command_line(&session.app), ":s/one/3");
    session.keys("X<ret>").await?;
    assert_eq!(text(&session.app), "X3 two\nthree four\n");
    session.end().await
}

/// What would leave the cmdline window is `E11`, a second cmdline window is
/// `E1292`, and the window stays as it is: the messages are no part of a
/// Golden. The messages are the Oracle's.
#[tokio::test(flavor = "multi_thread")]
async fn what_would_leave_the_cmdline_window_is_e11() -> anyhow::Result<()> {
    const E11: &str = "E11: Invalid in command-line window; <CR> executes, CTRL-C quits";

    let mut session = Session::new("#[o|]#ne two\nthree four\n").await?;
    session.keys(":2<ret>ggq:").await?;
    let window = "2\n\n";
    assert_eq!(text(&session.app), window);
    for keys in [
        "<C-w>k",
        "<C-w>w",
        "<C-w>p",
        "<C-w>s",
        "<C-w>v",
        "<C-w>n",
        "<C-w>o",
        "<C-w>r",
        "<C-w>x",
        "<C-w>K",
        "<C-w>T",
        "gt",
        "gT",
        "<C-^>",
        ":split<ret>",
        ":vsplit<ret>",
        ":new<ret>",
        ":vnew<ret>",
        ":only<ret>",
        ":e other<ret>",
        ":bnext<ret>",
        ":bprevious<ret>",
        ":tabnew<ret>",
        ":tabnext<ret>",
        ":wq<ret>",
        // an Inherited command: the file picker of the Leader menu
        "\\f",
        // `CTRL-F` on a command line of the window
        ":<C-f>",
    ] {
        session.keys(keys).await?;
        assert_eq!(status(&session.app), E11, "after {keys}");
        // a command line `CTRL-F` was typed on is still open
        session.keys("<esc>").await?;
        assert_eq!(text(&session.app), window, "after {keys}");
        assert_eq!(session.app.editor.tree.views().count(), 2, "after {keys}");
    }
    for keys in ["q:", "q/", "q?"] {
        session.keys(keys).await?;
        assert_eq!(
            status(&session.app),
            "E1292: Command-line window is already open",
            "after {keys}"
        );
        assert_eq!(text(&session.app), window, "after {keys}");
    }
    // the keys that give a window another size are no such commands
    session.keys("<C-w>-").await?;
    assert_eq!(status(&session.app), "");
    // and the window still runs its line
    session.keys("k<ret>x").await?;
    assert_eq!(text(&session.app), "one two\nhree four\n");
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn zz_and_zq_report_the_cmdline_window_errors() -> anyhow::Result<()> {
    let mut session = Session::new("#[o|]#ne\n").await?;
    session.keys("q:ZZ").await?;
    assert_eq!(status(&session.app), helix_view::cmdline::E11);
    session.keys("ZQ").await?;
    assert_eq!(status(&session.app), "E354: Invalid register name: '^@'");
    session.keys(":q<ret>").await?;
    session.end().await
}

/// The window's search moves to the match without finishing the Operator;
/// the following Motion deletes from the original position, not the match.
#[tokio::test(flavor = "multi_thread")]
async fn the_cmdline_window_of_a_search_line_of_an_operator() -> anyhow::Result<()> {
    test((
        "#[o|]#ne two\nthree four\n",
        "d/tw<C-f>ao<ret>l",
        "#[w|]#o\nthree four\n",
    ))
    .await?;
    test((
        "#[o|]#ne two\nthree four\n",
        "d/tw<C-f>:q<ret>x",
        "#[n|]#e two\nthree four\n",
    ))
    .await?;
    Ok(())
}
