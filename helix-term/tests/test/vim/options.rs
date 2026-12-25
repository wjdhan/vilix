//! Hand-written tests of family `options` (ticket 06): the options under their vim names and `:set`.
//!
//! Conformance cases are not written here: they are the files under
//! `conformance/cases/`, replayed by `conformance.rs`.
//!
//! What `:set` shows and reports is a message, which no Golden records. The
//! values expected here were read off Neovim 0.11.5 started with
//! `nvim --clean`, except where the Product defaults differ (ADR 0009).

use super::*;

use helix_view::{
    doc,
    options::{Opt, Value, DEFS},
};

/// The keys that type the Ex lines `lines`, each ended with `<CR>`.
fn ex(lines: &[&str]) -> String {
    lines
        .iter()
        .map(|line| {
            let typed = line
                .replace('<', "\0")
                .replace('>', "<gt>")
                .replace('\0', "<lt>")
                .replace('-', "<minus>");
            format!(":{typed}<ret>")
        })
        .collect()
}

/// An application on an unnamed buffer with no language, configured with
/// vilix's defaults.
fn app() -> anyhow::Result<Application> {
    AppBuilder::new().build()
}

/// Runs the Ex lines of each step on `app`. After each step `check` gets
/// the number of the step, the application and the message the step left.
async fn run_steps(
    mut app: Application,
    steps: &[&[&str]],
    check: &dyn Fn(usize, &Application, &str),
) -> anyhow::Result<()> {
    let keys: Vec<String> = steps.iter().map(|lines| ex(lines)).collect();
    let step = std::sync::atomic::AtomicUsize::new(0);
    let after = |app: &Application| {
        let message = app
            .editor
            .get_status()
            .map(|(message, _)| message.to_string())
            .unwrap_or_default();
        let step = step.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        check(step, app, &message);
    };
    let sequences = keys
        .iter()
        .map(|keys| (Some(keys.as_str()), Some(&after as &dyn Fn(&Application))))
        .collect();
    test_key_sequences(&mut app, sequences, false).await
}

/// Runs the Ex lines of each step on `app` and returns the message each
/// step left.
async fn messages_in(app: Application, steps: &[&[&str]]) -> anyhow::Result<Vec<String>> {
    let messages = std::sync::Mutex::new(Vec::new());
    run_steps(app, steps, &|_, _, message| {
        messages.lock().unwrap().push(message.to_string())
    })
    .await?;
    Ok(messages.into_inner().unwrap())
}

/// Runs the Ex lines on `app` and returns the message the last one left.
async fn message_in(app: Application, lines: &[&str]) -> anyhow::Result<String> {
    Ok(messages_in(app, &[lines]).await?.remove(0))
}

/// Runs the Ex lines on a fresh application and returns the message the last
/// one left.
async fn message(lines: &[&str]) -> anyhow::Result<String> {
    message_in(app()?, lines).await
}

/// Each row: Ex lines, and the message of the last one.
async fn check(rows: &[(&[&str], &str)]) -> anyhow::Result<()> {
    for (lines, expected) in rows {
        assert_eq!(&message(lines).await?, expected, "after {lines:?}");
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn set_switches_a_boolean_option_on_off_and_over() -> anyhow::Result<()> {
    check(&[
        (&["set expandtab", "set expandtab?"], "  expandtab"),
        (
            &["set expandtab", "set noexpandtab", "set expandtab?"],
            "noexpandtab",
        ),
        (
            &["set noexpandtab", "set invexpandtab", "set expandtab?"],
            "  expandtab",
        ),
        (
            &["set noexpandtab", "set expandtab!", "set expandtab?"],
            "  expandtab",
        ),
        (
            &[
                "set noexpandtab",
                "set expandtab!",
                "set expandtab!",
                "set expandtab?",
            ],
            "noexpandtab",
        ),
        (
            &["set noexpandtab", "set noexpandtab!", "set expandtab?"],
            "  expandtab",
        ),
        (
            &["set noexpandtab", "set expandtab&", "set expandtab?"],
            "  expandtab",
        ),
        // a boolean option takes no value, a number option no `no`
        (&["set expandtab=1"], "E474: Invalid argument: expandtab=1"),
        (&["set notabstop"], "E474: Invalid argument: notabstop"),
        (&["set tabstop!"], "E488: Trailing characters: tabstop!"),
        (
            &["set expandtab?x"],
            "E488: Trailing characters: expandtab?x",
        ),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn set_gives_a_number_option_a_value() -> anyhow::Result<()> {
    check(&[
        (&["set tabstop?"], "  tabstop=4"),
        // the name alone shows the value too
        (&["set tabstop"], "  tabstop=4"),
        (&["set tabstop=8", "set tabstop?"], "  tabstop=8"),
        (&["set tabstop:3", "set tabstop?"], "  tabstop=3"),
        (&["set tabstop=0x10", "set tabstop?"], "  tabstop=16"),
        (
            &["set tabstop=8", "set tabstop+=4", "set tabstop?"],
            "  tabstop=12",
        ),
        (
            &["set tabstop=8", "set tabstop-=4", "set tabstop?"],
            "  tabstop=4",
        ),
        (
            &["set tabstop=8", "set tabstop^=2", "set tabstop?"],
            "  tabstop=16",
        ),
        (
            &["set tabstop=8", "set tabstop&", "set tabstop?"],
            "  tabstop=4",
        ),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn set_adds_to_and_removes_from_lists_and_flags() -> anyhow::Result<()> {
    check(&[
        // a list of flags: no flag twice
        (
            &["set formatoptions+=ro", "set formatoptions?"],
            "  formatoptions=tcqjro",
        ),
        (
            &["set formatoptions+=tr", "set formatoptions?"],
            "  formatoptions=cqjtr",
        ),
        (
            &["set formatoptions^=n", "set formatoptions?"],
            "  formatoptions=ntcqj",
        ),
        (
            &["set formatoptions-=cq", "set formatoptions?"],
            "  formatoptions=tj",
        ),
        // flags are removed as written
        (
            &["set formatoptions-=qc", "set formatoptions?"],
            "  formatoptions=tcqj",
        ),
        // a comma list: a comma between the items, no item twice
        (
            &["set nrformats+=alpha", "set nrformats?"],
            "  nrformats=bin,hex,alpha",
        ),
        (
            &["set nrformats+=hex", "set nrformats?"],
            "  nrformats=bin,hex",
        ),
        (
            &["set nrformats^=octal", "set nrformats?"],
            "  nrformats=octal,bin,hex",
        ),
        (&["set nrformats-=bin", "set nrformats?"], "  nrformats=hex"),
        (&["set nrformats=", "set nrformats?"], "  nrformats="),
        (
            &["set matchpairs+=<:>", "set matchpairs?"],
            "  matchpairs=(:),{:},[:],<:>",
        ),
        (&["set whichwrap+=l", "set whichwrap?"], "  whichwrap=b,s,l"),
        (
            &["set colorcolumn=80,+1", "set colorcolumn?"],
            "  colorcolumn=80,+1",
        ),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn set_takes_several_options_on_one_line() -> anyhow::Result<()> {
    check(&[
        (
            &[
                "set ts=8 noet",
                "set tabstop=4 shiftwidth=2 expandtab",
                "set tabstop? shiftwidth? expandtab?",
            ],
            "  tabstop=4    shiftwidth=2    expandtab",
        ),
        (
            &["set iskeyword=@,48-57 tabstop=3", "set iskeyword? tabstop?"],
            "  iskeyword=@,48-57    tabstop=3",
        ),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn set_alone_lists_the_options_that_differ_from_their_default() -> anyhow::Result<()> {
    check(&[
        (&["set"], "--- Options ---"),
        (
            &["set tabstop=8 shiftwidth=2 noexpandtab", "set"],
            "--- Options ---  tabstop=8  shiftwidth=2  noexpandtab",
        ),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn number_resets_and_differences_use_the_product_default() -> anyhow::Result<()> {
    assert_eq!(
        messages_in(
            app()?,
            &[
                &["set nu?"],
                &["set"],
                &["set nu!", "set"],
                &["set nu&", "set nu?"],
                &["set nonu nu&vi", "set nu?"],
                &["set nonu nu&vim", "set nu?"],
                &["set nonu all&", "set nu?"],
                &["set"],
            ],
        )
        .await?,
        [
            "  number",
            "--- Options ---",
            "--- Options ---  nonumber",
            "  number",
            "  number",
            "  number",
            "  number",
            "--- Options ---",
        ]
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn configuring_line_numbers_does_not_redefine_their_defaults() -> anyhow::Result<()> {
    let mut config = helpers::test_config();
    config.editor.options.number = false;
    config.editor.options.relativenumber = false;
    let app = AppBuilder::new().with_config(config).build()?;
    assert_eq!(
        messages_in(
            app,
            &[
                &["set nu? rnu?"],
                &["set"],
                &["setlocal nu& rnu&vi", "setlocal"],
                &["setglobal"],
                &["setglobal nu& rnu&vim", "setglobal"],
                &["set nornu", "set rnu&", "set rnu?"],
                &["set nornu", "set all&", "set rnu?"],
            ],
        )
        .await?,
        [
            "nonumber  norelativenumber",
            "--- Options ---  nonumber  norelativenumber",
            "--- Options ---",
            "--- Options ---  nonumber  norelativenumber",
            "--- Options ---",
            "  relativenumber",
            "  relativenumber",
        ]
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_option_is_e518() -> anyhow::Result<()> {
    check(&[
        (&["set foo"], "E518: Unknown option: foo"),
        (&["set xyz?"], "E518: Unknown option: xyz?"),
        (&["set noxyz"], "E518: Unknown option: noxyz"),
        (&["setlocal foo=1"], "E518: Unknown option: foo=1"),
        (&["setglobal foo"], "E518: Unknown option: foo"),
        // options of vim that are outside the list, and Helix's settings
        (
            &["set listchars=tab:>-"],
            "E518: Unknown option: listchars=tab:>-",
        ),
        (
            &["set inccommand=split"],
            "E518: Unknown option: inccommand=split",
        ),
        (&["set completeopt?"], "E518: Unknown option: completeopt?"),
        (&["set auto-pairs"], "E518: Unknown option: auto-pairs"),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn an_invalid_value_is_refused_and_changes_nothing() -> anyhow::Result<()> {
    check(&[
        (
            &["set tabstop=0"],
            "E487: Argument must be positive: tabstop=0",
        ),
        (&["set tabstop=0", "set tabstop?"], "  tabstop=4"),
        (&["set ts=-1"], "E487: Argument must be positive: ts=-1"),
        (&["set sw=-1"], "E487: Argument must be positive: sw=-1"),
        (&["set tw=-1"], "E487: Argument must be positive: tw=-1"),
        (&["set ts=abc"], "E521: Number required after =: ts=abc"),
        (&["set ts="], "E521: Number required after =: ts="),
        (&["set ts=abc", "set ts?"], "  tabstop=4"),
        (&["set ff=foo"], "E474: Invalid argument: ff=foo"),
        (&["set ff=foo", "set ff?"], "  fileformat=unix"),
        (&["set fo=Z"], "E539: Illegal character <Z>: fo=Z"),
        (&["set fo=Z", "set fo?"], "  formatoptions=tcqj"),
        (&["set nf=foo"], "E474: Invalid argument: nf=foo"),
        (&["set sel=foo"], "E474: Invalid argument: sel=foo"),
        (&["set bs=foo"], "E474: Invalid argument: bs=foo"),
        (&["set cc=x"], "E474: Invalid argument: cc=x"),
        (&["set mps=ab"], "E474: Invalid argument: mps=ab"),
        (&["set cb=foo"], "E474: Invalid argument: cb=foo"),
        (&["set fdm=foo"], "E474: Invalid argument: fdm=foo"),
        // the fold methods outside the spec are refused too
        (&["set fdm=marker"], "E474: Invalid argument: fdm=marker"),
    ])
    .await
}

/// As in the Oracle: the arguments before the wrong one are done, the wrong
/// one and those after it are not.
#[tokio::test(flavor = "multi_thread")]
async fn an_error_ends_the_line_at_the_wrong_argument() -> anyhow::Result<()> {
    check(&[
        (&["set ts=6 foo sw=2"], "E518: Unknown option: foo"),
        (&["set ts=6 foo sw=2", "set ts?"], "  tabstop=6"),
        (&["set ts=6 foo sw=2", "set sw?"], "  shiftwidth=4"),
    ])
    .await
}

/// Every option has the short name vim gives it, in every form.
#[tokio::test(flavor = "multi_thread")]
async fn short_names_are_accepted_wherever_a_long_name_is() -> anyhow::Result<()> {
    // `:help option-list` of Neovim 0.11
    const SHORT: &[(&str, &str)] = &[
        ("ic", "ignorecase"),
        ("scs", "smartcase"),
        ("hls", "hlsearch"),
        ("is", "incsearch"),
        ("ws", "wrapscan"),
        ("ts", "tabstop"),
        ("sw", "shiftwidth"),
        ("sts", "softtabstop"),
        ("et", "expandtab"),
        ("ai", "autoindent"),
        ("sr", "shiftround"),
        ("sta", "smarttab"),
        ("tw", "textwidth"),
        ("fo", "formatoptions"),
        ("js", "joinspaces"),
        ("nf", "nrformats"),
        ("isk", "iskeyword"),
        ("mps", "matchpairs"),
        ("bs", "backspace"),
        ("ww", "whichwrap"),
        ("ve", "virtualedit"),
        ("sel", "selection"),
        ("sol", "startofline"),
        ("top", "tildeop"),
        ("cb", "clipboard"),
        ("ul", "undolevels"),
        ("ma", "modifiable"),
        ("ro", "readonly"),
        ("ff", "fileformat"),
        ("fixeol", "fixendofline"),
        ("ft", "filetype"),
        ("to", "timeout"),
        ("tm", "timeoutlen"),
        ("mmd", "maxmapdepth"),
        ("nu", "number"),
        ("rnu", "relativenumber"),
        ("lbr", "linebreak"),
        ("so", "scrolloff"),
        ("siso", "sidescrolloff"),
        ("ss", "sidescroll"),
        ("cul", "cursorline"),
        ("cc", "colorcolumn"),
        ("stal", "showtabline"),
        ("ls", "laststatus"),
        ("scr", "scroll"),
        ("sb", "splitbelow"),
        ("spr", "splitright"),
        ("ea", "equalalways"),
        ("wh", "winheight"),
        ("wiw", "winwidth"),
        ("wmh", "winminheight"),
        ("wmw", "winminwidth"),
        ("hid", "hidden"),
        ("aw", "autowrite"),
        ("ar", "autoread"),
        ("cf", "confirm"),
        ("fdm", "foldmethod"),
        ("fdl", "foldlevel"),
        ("fdls", "foldlevelstart"),
        ("fen", "foldenable"),
        ("fml", "foldminlines"),
        ("fdo", "foldopen"),
        ("fcl", "foldclose"),
    ];
    let queries: Vec<String> = SHORT
        .iter()
        .flat_map(|(short, long)| [format!("set {long}?"), format!("set {short}?")])
        .collect();
    let steps: Vec<[&str; 1]> = queries.iter().map(|query| [query.as_str()]).collect();
    let steps: Vec<&[&str]> = steps.iter().map(|step| &step[..]).collect();
    let shown = messages_in(app()?, &steps).await?;
    for ((short, long), shown) in SHORT.iter().zip(shown.chunks(2)) {
        assert!(shown[0].contains(long), "{long}: {}", shown[0]);
        assert_eq!(shown[1], shown[0], "{short}");
    }
    // the options with no short name
    for long in ["magic", "wrap", "list"] {
        let shown = message(&[&format!("set {long}?")]).await?;
        assert!(shown.contains(long), "{long}: {shown}");
    }
    assert_eq!(DEFS.len(), SHORT.len() + 3, "an option is not tested");

    check(&[
        (&["set noet", "set et", "set et?"], "  expandtab"),
        (
            &["set noet", "set invet", "set et!", "set et?"],
            "noexpandtab",
        ),
        (&["setlocal ts=6", "setlocal ts?"], "  tabstop=6"),
        (&["setglobal ts=6", "setglobal ts?"], "  tabstop=6"),
        (&["set fo+=r", "set fo?"], "  formatoptions=tcqjr"),
    ])
    .await
}

/// The value of every option in `nvim --clean` (0.11.5), on an empty buffer
/// with no file type.
const ORACLE: &[(&str, &str)] = &[
    ("ignorecase", "false"),
    ("smartcase", "false"),
    ("hlsearch", "true"),
    ("incsearch", "true"),
    ("wrapscan", "true"),
    ("magic", "true"),
    ("tabstop", "8"),
    ("shiftwidth", "8"),
    ("softtabstop", "0"),
    ("expandtab", "false"),
    ("autoindent", "true"),
    ("shiftround", "false"),
    ("smarttab", "true"),
    ("textwidth", "0"),
    ("formatoptions", "tcqj"),
    ("joinspaces", "false"),
    ("nrformats", "bin,hex"),
    ("iskeyword", "@,48-57,_,192-255"),
    ("matchpairs", "(:),{:},[:]"),
    ("backspace", "indent,eol,start"),
    ("whichwrap", "b,s"),
    ("virtualedit", ""),
    ("selection", "inclusive"),
    ("startofline", "false"),
    ("tildeop", "false"),
    ("clipboard", ""),
    ("undolevels", "1000"),
    ("modifiable", "true"),
    ("readonly", "false"),
    ("fileformat", "unix"),
    ("fixendofline", "true"),
    ("filetype", ""),
    ("timeout", "true"),
    ("timeoutlen", "1000"),
    ("maxmapdepth", "1000"),
    ("number", "false"),
    ("relativenumber", "false"),
    ("wrap", "true"),
    ("linebreak", "false"),
    ("scrolloff", "0"),
    ("sidescrolloff", "0"),
    ("sidescroll", "1"),
    ("cursorline", "false"),
    ("list", "false"),
    ("colorcolumn", ""),
    ("showtabline", "1"),
    ("laststatus", "2"),
    ("scroll", "11"),
    ("splitbelow", "false"),
    ("splitright", "false"),
    ("equalalways", "true"),
    ("winheight", "1"),
    ("winwidth", "20"),
    ("winminheight", "1"),
    ("winminwidth", "1"),
    ("hidden", "true"),
    ("autowrite", "false"),
    ("autoread", "true"),
    ("confirm", "false"),
    ("foldmethod", "manual"),
    ("foldlevel", "0"),
    ("foldlevelstart", "-1"),
    ("foldenable", "true"),
    ("foldminlines", "1"),
    (
        "foldopen",
        "block,hor,mark,percent,quickfix,search,tag,undo",
    ),
    ("foldclose", ""),
];

/// Check the full option inventory against the Oracle, allowing only the
/// six Product defaults in ADR 0009.
#[tokio::test(flavor = "multi_thread")]
async fn only_approved_product_defaults_differ_from_the_oracle() -> anyhow::Result<()> {
    const PRODUCT_DEFAULTS: &[(&str, &str)] = &[
        ("number", "true"),
        ("relativenumber", "true"),
        ("expandtab", "true"),
        ("shiftwidth", "4"),
        ("tabstop", "4"),
        ("scrolloff", "3"),
    ];
    // `scroll` is 0 until it is set, which means half the height of the
    // window, as in vim; the Oracle reports that half, 11 of 22 lines.
    const DERIVED: &[(&str, &str)] = &[("scroll", "0")];

    // the product's own configuration, not the one tests run under
    let app = AppBuilder::new()
        .with_config(Config {
            editor: helix_view::editor::Config {
                // the two settings a test application cannot do without
                lsp: helpers::test_editor_config().lsp,
                workspace_trust: helpers::test_editor_config().workspace_trust,
                ..Default::default()
            },
            ..Default::default()
        })
        .build()?;

    assert_eq!(ORACLE.len(), DEFS.len(), "an option has no recorded value");
    for (name, oracle) in ORACLE {
        // a new file gets the line ends of the platform, in vim too
        if *name == "fileformat" && cfg!(windows) {
            continue;
        }
        let opt = Opt::named(name).unwrap_or_else(|| panic!("no option `{name}`"));
        let expected = PRODUCT_DEFAULTS
            .iter()
            .chain(DERIVED)
            .find(|(other, _)| other == name)
            .map_or(*oracle, |(_, value)| value);
        let value = match app.editor.option(opt) {
            Value::Bool(value) => value.to_string(),
            Value::Number(value) => value.to_string(),
            Value::String(value) => value,
        };
        assert_eq!(value, expected, "the default of `{name}`");
    }
    // Pairing is an editor setting, not a seventh Vim option.
    assert!(Opt::named("auto-pairs").is_none());
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn setlocal_and_setglobal_keep_to_the_scope_of_a_buffer_option() -> anyhow::Result<()> {
    check(&[
        (&["setlocal ts=8", "setlocal ts?"], "  tabstop=8"),
        (&["setlocal ts=8", "setglobal ts?"], "  tabstop=4"),
        (&["setglobal ts=8", "setlocal ts?"], "  tabstop=4"),
        (&["setglobal ts=8", "setglobal ts?"], "  tabstop=8"),
        (&["set ts=8", "setglobal ts?"], "  tabstop=8"),
        (&["set ts=8", "setlocal ts?"], "  tabstop=8"),
        // a new buffer starts from the global value
        (&["setglobal ts=8", "new", "setlocal ts?"], "  tabstop=8"),
        (&["setlocal ts=8", "new", "setlocal ts?"], "  tabstop=4"),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn setlocal_and_setglobal_keep_to_the_scope_of_a_window_option() -> anyhow::Result<()> {
    check(&[
        (
            &["setlocal cursorline", "setglobal cursorline?"],
            "nocursorline",
        ),
        (
            &["setglobal cursorline", "setlocal cursorline?"],
            "nocursorline",
        ),
    ])
    .await?;
    // a split takes the options of the window it splits
    for (lines, expected) in [
        (
            &["setlocal cursorline", "sp", "setlocal cursorline?"][..],
            "  cursorline",
        ),
        (
            &["setglobal cursorline", "sp", "setlocal cursorline?"],
            "nocursorline",
        ),
        (&["setlocal nonu", "sp", "setlocal nu?"], "nonumber"),
    ] {
        // the second step closes the split, so that the application can end
        let shown = messages_in(app()?, &[lines, &["q"]]).await?;
        assert_eq!(shown[0], expected, "{lines:?}");
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_global_option_has_one_value_for_every_set_command() -> anyhow::Result<()> {
    check(&[
        (&["setlocal ic", "setglobal ic?"], "  ignorecase"),
        (&["setglobal ic", "setlocal ic?"], "  ignorecase"),
        (&["setlocal ic", "new", "set ic?"], "  ignorecase"),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_global_local_option_is_overridden_by_setlocal_only() -> anyhow::Result<()> {
    check(&[
        (&["setlocal so=5", "setlocal so?"], "  scrolloff=5"),
        (&["setlocal so=5", "setglobal so?"], "  scrolloff=3"),
        (&["setlocal so=5", "set so?"], "  scrolloff=5"),
        // -1 is how `:setlocal` shows that the window overrides nothing
        (&["setglobal so=7", "setlocal so?"], "  scrolloff=-1"),
        (&["setglobal so=7", "set so?"], "  scrolloff=7"),
        // `:set` takes the override back
        (
            &["setlocal so=5", "set so=3", "setlocal so?"],
            "  scrolloff=-1",
        ),
        (&["setlocal so=5", "set so=3", "set so?"], "  scrolloff=3"),
        (
            &["setlocal so=5", "setlocal so<", "setlocal so?"],
            "  scrolloff=-1",
        ),
        (
            &["setlocal so=5", "setlocal so<", "set so?"],
            "  scrolloff=3",
        ),
    ])
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn scrolloff_resets_and_differences_ignore_the_configured_margin() -> anyhow::Result<()> {
    let mut config = helpers::test_config();
    config.editor.options.scrolloff = 0;
    let app = AppBuilder::new().with_config(config).build()?;
    let old = "--- Options ---  scrolloff=0";
    let reset = "  scrolloff=3";
    let unchanged = "--- Options ---";
    assert_eq!(
        messages_in(
            app,
            &[
                &["set"],
                &["setlocal so&vi", "set so?"],
                &["setlocal"],
                &["setglobal"],
                &["setglobal so&vim", "setglobal so?"],
                &["setglobal"],
                &["set so=0", "set so&", "set so?"],
                &["set so=0", "set all&", "set so?"],
                &["set"],
            ],
        )
        .await?,
        [old, reset, unchanged, old, reset, unchanged, reset, reset, unchanged]
    );
    Ok(())
}

/// `:set-option` and its companions keep Helix's remaining settings; `:set`
/// is vim's.
#[tokio::test(flavor = "multi_thread")]
async fn the_helix_setting_commands_still_work_under_their_full_names() -> anyhow::Result<()> {
    assert_eq!(
        messages_in(
            app()?,
            &[
                &["get-option auto-pairs"],
                &["set-option auto-pairs false"],
                &["set"],
                &["set all&", "get-option auto-pairs"],
                &["toggle-option auto-format"],
                &["get auto-format"],
                &["toggle auto-format"],
                // the vim options are not among them, and stay as they are
                &["get-option scrolloff"],
                &["set-option tabstop 4"],
                &["set ts=6", "set-option auto-pairs true"],
                &["set ts?"],
                // `:set` no longer reads Helix's `key value`
                &["set auto-format false"],
            ]
        )
        .await?,
        [
            "true",
            "",
            "--- Options ---",
            "false",
            "'auto-format' is now set to false",
            "false",
            "'auto-format' is now set to true",
            "'get-option': Unknown key `scrolloff`",
            "'set-option': Unknown key `tabstop`",
            "",
            "  tabstop=6",
            "E518: Unknown option: auto-format",
        ]
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn one_local_change_fixes_all_three_indentation_options() -> anyhow::Result<()> {
    let query = "set et? sw? ts?";
    assert_eq!(
        messages_in(
            app()?,
            &[
                &["set ft=javascript", "setlocal ts=6", "set ft=go", query],
                &["setglobal et? sw? ts?"],
                &["setlocal noet sw=8 ts=8 sts=0", "new", query],
                &["set noet sw=2 ts=2", query],
                &["setglobal et? sw? ts?"],
                &["setglobal et sw=3 ts=3", query],
                &["new", query],
            ],
        )
        .await?,
        [
            "  expandtab    shiftwidth=2    tabstop=6",
            "  expandtab    shiftwidth=4    tabstop=4",
            "  expandtab    shiftwidth=4    tabstop=4",
            "noexpandtab    shiftwidth=2    tabstop=2",
            "noexpandtab    shiftwidth=2    tabstop=2",
            "noexpandtab    shiftwidth=2    tabstop=2",
            "  expandtab    shiftwidth=3    tabstop=3",
        ]
    );
    Ok(())
}

fn with_previous_indentation() -> AppBuilder {
    let mut config = helpers::test_config();
    config.editor.options.expandtab = false;
    config.editor.options.tabstop = 8;
    config.editor.options.shiftwidth = 8;
    AppBuilder::new().with_config(config)
}

#[tokio::test(flavor = "multi_thread")]
async fn indentation_resets_ignore_configured_values() -> anyhow::Result<()> {
    let old = "--- Options ---  tabstop=8  shiftwidth=8  noexpandtab";
    let reset = "  expandtab    shiftwidth=4    tabstop=4";
    assert_eq!(
        messages_in(
            with_previous_indentation().build()?,
            &[
                &["set"],
                &["setlocal et& sw&vi ts&vim", "set et? sw? ts?"],
                &["setlocal"],
                &["setglobal"],
                &["set all&", "setglobal et? sw? ts?"],
                &["setglobal"],
            ],
        )
        .await?,
        [old, reset, "--- Options ---", old, reset, "--- Options ---"]
    );
    Ok(())
}

/// A file of a language is indented as the language says; `:set` overrides
/// that in the buffer.
#[tokio::test(flavor = "multi_thread")]
async fn indentation_options_come_from_the_language_of_the_buffer() -> anyhow::Result<()> {
    let file = tempfile::Builder::new().suffix(".rs").tempfile()?;
    // Configure the previous fallback so all three values differ from Rust's.
    let rust = || {
        with_previous_indentation()
            .with_file(file.path(), None)
            .build()
    };

    for (lines, expected) in [
        // languages.toml: rust = { tab-width = 4, unit = "    " }
        (&["set ft?"][..], "  filetype=rust"),
        (&["set ts?"], "  tabstop=4"),
        (&["set sw?"], "  shiftwidth=4"),
        (&["set et?"], "  expandtab"),
        // the global values are not the language's
        (&["setglobal ts?"], "  tabstop=8"),
        (&["setglobal et?"], "noexpandtab"),
        // a value set in the buffer wins, and leaves the others alone
        (&["set ts=2", "set ts?"], "  tabstop=2"),
        (&["set ts=2", "set sw?"], "  shiftwidth=4"),
        (&["set noet", "set sw?"], "  shiftwidth=4"),
        // another buffer with no language has the configured fallback
        (&["new", "set ts?"], "  tabstop=8"),
        (&["new", "set sw?"], "  shiftwidth=8"),
        (&["new", "set et?"], "noexpandtab"),
        (&["new", "set ft?"], "  filetype="),
    ] {
        assert_eq!(message_in(rust()?, lines).await?, expected, "{lines:?}");
    }

    // a file with no language keeps the fallback whatever its text looks like
    let file = helpers::temp_file_with_contents("if x:\n  y\n  if z:\n    w\n")?;
    let plain = AppBuilder::new().with_file(file.path(), None).build()?;
    assert_eq!(
        messages_in(plain, &[&["set et?"], &["set sw?"]]).await?,
        ["  expandtab", "  shiftwidth=4"]
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn set_filetype_switches_the_language_of_the_buffer() -> anyhow::Result<()> {
    run_steps(
        with_previous_indentation().build()?,
        &[
            &["set ft=rust", "set ft?"],
            &["set sw?"],
            &["set ft=", "set ft?"],
            &["set ft=rust", "set ft=nosuchlanguage"],
        ],
        &|step, app, message| {
            let language = doc!(app.editor).language_name();
            match step {
                0 => assert_eq!((message, language), ("  filetype=rust", Some("rust"))),
                // and with it what the language says about indentation
                1 => assert_eq!(message, "  shiftwidth=4"),
                2 => assert_eq!((message, language), ("  filetype=", None)),
                // a language that does not exist changes nothing
                _ => {
                    assert!(message.contains("nosuchlanguage"), "{message}");
                    assert_eq!(language, Some("rust"));
                }
            }
        },
    )
    .await
}

/// The first lines of the screen, as drawn after the Ex lines.
async fn screen_after(buffer: &str, lines: &[&str]) -> anyhow::Result<Vec<String>> {
    let mut app = AppBuilder::new().with_input_text(buffer).build()?;
    let screen = std::sync::Mutex::new(Vec::new());
    test_key_sequence(
        &mut app,
        Some(&ex(lines)),
        Some(&|app| *screen.lock().unwrap() = app.screen()),
        false,
    )
    .await?;
    Ok(screen.into_inner().unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn number_and_relativenumber_draw_the_line_number_column() -> anyhow::Result<()> {
    let mut session = super::misc::Session::new("one\n#[t|]#wo\nthree\n").await?;
    let numbers = |app: &Application| {
        let screen = app.screen();
        ["one", "two", "three"]
            .iter()
            .zip(&screen)
            .map(|(text, line)| {
                let (gutter, _) = line.split_once(text).expect("the line is drawn");
                gutter.trim().to_string()
            })
            .collect::<Vec<_>>()
    };

    assert_eq!(numbers(&session.app), ["1", "2", "1"]);
    session.keys("j").await?;
    assert_eq!(numbers(&session.app), ["2", "1", "3"]);
    session.keys(":set nornu<ret>").await?;
    assert_eq!(numbers(&session.app), ["1", "2", "3"]);
    session.keys(":set nonu rnu<ret>").await?;
    assert_eq!(numbers(&session.app), ["2", "1", "0"]);

    let start = |app: &Application| app.screen()[0].find("one").unwrap();
    let numbered = start(&session.app);
    session.keys(":set nornu<ret>").await?;
    assert_eq!(numbers(&session.app), ["", "", ""]);
    assert!(start(&session.app) < numbered);
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn number_options_respect_a_layout_without_gutters() -> anyhow::Result<()> {
    let mut config = helpers::test_config();
    config.editor.gutters.layout.clear();
    let app = AppBuilder::new()
        .with_config(config)
        .with_input_text("#[o|]#ne\ntwo\n")
        .build()?;
    let session = super::misc::Session::of(app).await?;
    assert!(session.app.screen()[0].starts_with("one"));
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn relative_numbers_are_window_local() -> anyhow::Result<()> {
    use super::misc::{message, Session};

    let mut session = Session::new("one\n#[t|]#wo\nthree\n").await?;
    session.keys(":split<ret>:setlocal nornu<ret>").await?;
    for (keys, expected) in [
        (":set rnu?<ret>", "norelativenumber"),
        (":setglobal rnu?<ret>", "  relativenumber"),
        ("<C-w>w:set rnu?<ret>", "  relativenumber"),
        (":set nornu<ret>:setlocal rnu?<ret>", "norelativenumber"),
        (":setglobal rnu?<ret>", "norelativenumber"),
    ] {
        session.keys(keys).await?;
        assert_eq!(message(&session.app), expected, "{keys}");
    }
    session.end().await
}

#[tokio::test(flavor = "multi_thread")]
async fn list_switches_the_drawing_of_whitespace() -> anyhow::Result<()> {
    let buffer = "#[\t|]#one\n";
    let plain = screen_after(buffer, &["set list?"]).await?;
    assert!(!plain[0].contains('→'), "{:?}", plain[0]);
    let listed = screen_after(buffer, &["set list"]).await?;
    assert!(listed[0].contains('→'), "{:?}", listed[0]);
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn wrap_and_linebreak_decide_where_a_long_line_breaks() -> anyhow::Result<()> {
    // 15 words of 9 characters: longer than the 120 columns of the test screen
    let line = "abcdefgh ".repeat(15);
    let buffer = format!("#[a|]#{}\n", &line[1..]);
    let rows = |screen: &[String]| -> Vec<String> {
        screen[..2]
            .iter()
            .map(|row| row.trim_end().to_string())
            .collect()
    };

    // `wrap` is on out of the box and breaks at the edge of the window
    let wrapped = rows(&screen_after(&buffer, &["set wrap?"]).await?);
    assert!(wrapped[0].ends_with("abcdefgh abcde"), "{wrapped:?}");
    assert!(wrapped[1].contains("fgh abcdefgh"), "{wrapped:?}");
    // `linebreak` breaks between words
    let broken = rows(&screen_after(&buffer, &["set linebreak"]).await?);
    assert!(broken[0].ends_with("abcdefgh abcdefgh"), "{broken:?}");
    assert!(broken[1].contains("abcdefgh abcdefgh"), "{broken:?}");
    // without `wrap` the rest of the line is off the screen
    let cut = rows(&screen_after(&buffer, &["set nowrap"]).await?);
    assert!(cut[0].ends_with("abcdefgh abcde"), "{cut:?}");
    assert!(!cut[1].contains("abcdefgh"), "{cut:?}");
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn buffer_options_that_helix_had_under_other_names_act_on_the_buffer() -> anyhow::Result<()> {
    use helix_core::LineEnding;

    run_steps(
        app()?,
        &[
            &["set ff=dos"],
            &["set ff=unix"],
            &["set readonly"],
            &["set noro"],
        ],
        &|step, app, _| {
            let doc = doc!(app.editor);
            match step {
                // fileformat changes the write format, not the in-memory terminator.
                0 => assert_eq!(doc.write_ending(), LineEnding::Crlf),
                1 => assert_eq!(doc.write_ending(), LineEnding::LF),
                2 => assert!(doc.readonly),
                _ => assert!(!doc.readonly),
            }
        },
    )
    .await?;

    // `fixendofline` is what adds the missing line end when writing
    for (lines, written) in [
        (&["w"][..], "one\n"),
        (&["set nofixeol", "w"], "one"),
        (&["setglobal nofixeol", "w"], "one\n"),
    ] {
        let mut file = tempfile::NamedTempFile::new()?;
        let mut app = AppBuilder::new()
            .with_file(file.path(), None)
            .with_input_text("#[o|]#ne")
            .build()?;
        test_key_sequence(&mut app, Some(&ex(lines)), None, false).await?;
        helpers::reload_file(&mut file)?;
        helpers::assert_file_has_content(&mut file, &written.replace('\n', LINE_END))?;
    }
    Ok(())
}

const LINE_END: &str = helix_core::NATIVE_LINE_ENDING.as_str();

/// A buffer with `modifiable` off takes no change: the command fails with
/// E21 (the message of nvim 0.11.5), and with the option back on it works.
#[tokio::test(flavor = "multi_thread")]
async fn nomodifiable_refuses_a_change_with_e21() -> anyhow::Result<()> {
    let app = || AppBuilder::new().with_input_text("#[o|]#ne two\n").build();
    let after = |text: &'static str, message: &'static str| {
        move |app: &Application| {
            assert_eq!(doc!(app.editor).text().to_string(), text);
            let status = app.editor.get_status().map(|(m, _)| m.to_string());
            assert_eq!(status.unwrap_or_default(), message);
        }
    };
    const E21: &str = "E21: Cannot make changes, 'modifiable' is off";
    for keys in ["x", "dw", "p", "vex", "ia"] {
        let keys = format!("{}{keys}", ex(&["set nomodifiable"]));
        test_key_sequence(
            &mut app()?,
            Some(&keys),
            Some(&after("one two\n", E21)),
            false,
        )
        .await?;
    }
    let keys = format!("{}x", ex(&["set nomodifiable", "set modifiable"]));
    test_key_sequence(
        &mut app()?,
        Some(&keys),
        Some(&after("ne two\n", "")),
        false,
    )
    .await
}

/// What `config.toml` says is what the editor starts with.
#[tokio::test(flavor = "multi_thread")]
async fn options_written_in_the_configuration_are_the_values_the_editor_starts_with(
) -> anyhow::Result<()> {
    let config = Config::load(
        Ok(&"[editor]\ntabstop = 8\net = false\nscrolloff = 0\nnumber = false\nauto-format = false\n"
            .to_string()),
        Err(helix_term::config::ConfigLoadError::default()),
    )
    .map_err(|error| anyhow::anyhow!("{error}"))?;
    let app = AppBuilder::new()
        .with_config(Config {
            editor: helix_view::editor::Config {
                options: config.editor.options.clone(),
                ..helpers::test_editor_config()
            },
            ..Default::default()
        })
        .build()?;
    assert!(!config.editor.auto_format);

    assert_eq!(
        messages_in(
            app,
            &[
                &["set ts?"],
                &["setglobal ts?"],
                &["set et?"],
                &["set so?"],
                &["set nu? rnu?"],
                &["set sw?"],
            ]
        )
        .await?,
        [
            "  tabstop=8",
            "  tabstop=8",
            "noexpandtab",
            "  scrolloff=0",
            "nonumber    relativenumber",
            "  shiftwidth=4",
        ]
    );
    Ok(())
}

// What the options below draw was read off Neovim 0.11.5 started with
// `nvim --clean` on a screen of 80 columns and 24 lines, cell by cell
// (`screenstring()` and `screenattr()`), and the sizes of the windows with
// `winheight()` and `win_screenpos()`.

/// Where each window of the current tab page draws its text, from the top
/// left one on.
fn text_areas(app: &Application) -> Vec<helix_view::graphics::Rect> {
    let mut areas: Vec<_> = app
        .editor
        .tree
        .views()
        .map(|(view, _)| view.inner_area(app.editor.document(view.doc).unwrap()))
        .collect();
    areas.sort_by_key(|area| (area.y, area.x));
    areas
}

/// Whether the cell is painted as the cursor line and the colour columns
/// are, which have one background in the theme of the tests.
fn painted(app: &Application, x: u16, y: u16) -> bool {
    let theme = &app.editor.theme;
    let paint = theme.get("ui.cursorline.primary").bg;
    assert!(paint.is_some() && paint == theme.get("ui.virtual.ruler").bg);
    assert_ne!(paint, theme.get("ui.background").bg);
    app.screen_style(x, y).unwrap().bg == paint
}

/// The lines of the window at `area`, from 1, that are painted from the
/// first column of the text to the last one of the window.
fn painted_lines(app: &Application, area: helix_view::graphics::Rect) -> Vec<u16> {
    (0..6)
        .filter(|row| {
            let y = area.y + row;
            let ends = [painted(app, area.x, y), painted(app, area.right() - 1, y)];
            assert_eq!(ends[0], ends[1], "row {row} is painted in part");
            ends[0]
        })
        .map(|row| row + 1)
        .collect()
}

/// As in the Oracle: `cursorline` paints the line of the cursor over the
/// width of the window, in every window that has the option on and not in
/// the current one only, and it is an option of the window.
#[tokio::test(flavor = "multi_thread")]
async fn cursorline_paints_the_line_of_the_cursor_in_every_window_that_has_it() -> anyhow::Result<()>
{
    let mut app = AppBuilder::new()
        .with_input_text("one\n#[t|]#wo\nthree\nfour\n")
        .build()?;
    // the painted lines of each window are `expected`
    let lines = |app: &Application, expected: &[&[u16]]| {
        let painted: Vec<Vec<u16>> = text_areas(app)
            .into_iter()
            .map(|area| painted_lines(app, area))
            .collect();
        assert_eq!(painted, expected);
    };
    test_key_sequences(
        &mut app,
        vec![
            (
                Some(":set cursorline?<ret>"),
                Some(&|app| lines(app, &[&[]])),
            ),
            (
                Some(":set cursorline<ret>"),
                Some(&|app| lines(app, &[&[2]])),
            ),
            (Some("j"), Some(&|app| lines(app, &[&[3]]))),
            // the new window has the option of the one it was split from,
            // and the window that is left keeps its line painted
            (Some(":split<ret>k"), Some(&|app| lines(app, &[&[2], &[3]]))),
            (
                Some(":setlocal nocursorline<ret>"),
                Some(&|app| lines(app, &[&[], &[3]])),
            ),
            (Some("<C-w>jk"), Some(&|app| lines(app, &[&[], &[2]]))),
        ],
        false,
    )
    .await
}

/// The columns of the text, from 1, that are painted in the row `row` (from
/// 0) of the window at `area`.
fn painted_columns(app: &Application, area: helix_view::graphics::Rect, row: u16) -> Vec<u16> {
    (0..area.width)
        .filter(|column| painted(app, area.x + column, area.y + row))
        .map(|column| column + 1)
        .collect()
}

/// As in the Oracle: `colorcolumn` paints its columns on the lines of the
/// text and not below them, also where a line has ended. A column counts on
/// through the screen rows of a wrapped line and moves with the text of a
/// window that is scrolled sideways. `+N` and `-N` count from `textwidth`
/// and name nothing while that is 0; an item that comes to column 0 switches
/// all of them off. It is an option of the window.
#[tokio::test(flavor = "multi_thread")]
async fn colorcolumn_paints_its_columns_on_the_lines_of_the_text() -> anyhow::Result<()> {
    // the first line is longer than the 120 columns of the test screen
    let long = "abcdefghij".repeat(13);
    let buffer = format!("{long}\n#[a|]#lpha\n\nlast\n");
    // how wide the text of the window is
    let width = std::cell::Cell::new(0);
    let mut app = AppBuilder::new().with_input_text(&buffer).build()?;
    test_key_sequence(
        &mut app,
        Some(":set colorcolumn?<ret>"),
        Some(&|app| width.set(text_areas(app)[0].width)),
        false,
    )
    .await?;
    assert!((100..130).contains(&width.get()));
    let wrapped = format!(":set colorcolumn=5,{}<ret>", width.get() + 10);

    let mut app = AppBuilder::new().with_input_text(&buffer).build()?;
    // the rows of the first window: two of the long line, `alpha`, the empty
    // line, `last`, and the first row below the text
    // the painted columns of the first of these rows are `expected`
    let rows = |app: &Application, expected: &[&[u16]]| {
        let area = text_areas(app)[0];
        let painted: Vec<Vec<u16>> = (0..expected.len() as u16)
            .map(|row| painted_columns(app, area, row))
            .collect();
        assert_eq!(painted, expected);
    };
    let none: &[&[u16]] = &[&[], &[], &[], &[], &[], &[]];
    test_key_sequences(
        &mut app,
        vec![
            (Some(":set colorcolumn?<ret>"), Some(&|app| rows(app, none))),
            (
                Some(":set colorcolumn=5<ret>"),
                Some(&|app| rows(app, &[&[5], &[], &[5], &[5], &[5], &[]])),
            ),
            (
                Some(":set colorcolumn=3,+2 textwidth=10<ret>"),
                Some(&|app| rows(app, &[&[3, 12], &[], &[3, 12], &[3, 12], &[3, 12], &[]])),
            ),
            (
                Some(":set colorcolumn=<minus>2<ret>"),
                Some(&|app| rows(app, &[&[8], &[], &[8]])),
            ),
            // column 0 switches all columns off, a column before it only itself
            (
                Some(":set colorcolumn=5,<minus>10<ret>"),
                Some(&|app| rows(app, none)),
            ),
            (
                Some(":set colorcolumn=5,<minus>12<ret>"),
                Some(&|app| rows(app, &[&[5], &[], &[5]])),
            ),
            (
                Some(":set colorcolumn=5,0<ret>"),
                Some(&|app| rows(app, none)),
            ),
            (
                Some(":set colorcolumn=+1,5 textwidth=0<ret>"),
                Some(&|app| rows(app, &[&[5], &[], &[5]])),
            ),
            (
                Some(":set colorcolumn=+1<ret>"),
                Some(&|app| rows(app, none)),
            ),
            // a column past the width of the window is in the second row of
            // a wrapped line
            (
                Some(wrapped.as_str()),
                Some(&|app| rows(app, &[&[5], &[10], &[5], &[5], &[5], &[]])),
            ),
            // without `wrap` a line is one row, and the columns move with
            // the text
            (
                Some(":set colorcolumn=5 nowrap<ret>"),
                Some(&|app| rows(app, &[&[5], &[5], &[5], &[5], &[], &[]])),
            ),
            (Some("ggzl"), Some(&|app| rows(app, &[&[4], &[4]]))),
            // a column in a character of two cells is painted with the
            // character, where that starts
            (
                Some("zeGo全角<esc>:set colorcolumn=3<ret>"),
                Some(&|app| rows(app, &[&[3], &[3], &[3], &[3], &[3]])),
            ),
            (
                Some(":set colorcolumn=4<ret>"),
                Some(&|app| rows(app, &[&[4], &[4], &[4], &[4], &[]])),
            ),
            (
                Some("ddgg:set colorcolumn=5<ret>:split<ret>:setlocal colorcolumn=8<ret>"),
                Some(&|app| {
                    let areas = text_areas(app);
                    assert_eq!(painted_columns(app, areas[0], 0), [8u16]);
                    assert_eq!(painted_columns(app, areas[1], 0), [5u16]);
                }),
            ),
        ],
        false,
    )
    .await
}

/// The height of the text of each window, from the top left one on, and the
/// rows of the screen that are a status line.
fn heights_and_status_lines(app: &Application) -> (Vec<u16>, Vec<usize>) {
    let heights = text_areas(app).iter().map(|area| area.height).collect();
    let screen = app.screen();
    let status = (0..screen.len() - 1)
        .filter(|&row| screen[row].contains("[scratch]"))
        .collect();
    (heights, status)
}

/// As in the Oracle, on a screen of 150 lines whose last one is the command
/// line: with `laststatus=2` every window has a status line; with 1 the
/// windows at the bottom have one only while there are two windows or more,
/// with 0 never, and the line goes to their text; with 3 there is one status
/// line at the bottom, of the current window, and a line of `─` where the
/// others were. A value below 0 acts as 0, one above 3 as 2.
#[tokio::test(flavor = "multi_thread")]
async fn laststatus_says_which_windows_have_a_status_line() -> anyhow::Result<()> {
    let steps: &[(&[&str], &[u16], &[usize])] = &[
        (&["set laststatus?"], &[148], &[148]),
        (&["set laststatus=1"], &[149], &[]),
        (&["set laststatus=0"], &[149], &[]),
        (&["set laststatus=3"], &[148], &[148]),
        (&["set laststatus=-1"], &[149], &[]),
        (&["set laststatus=4"], &[148], &[148]),
        (&["set laststatus=2", "split"], &[74, 73], &[74, 148]),
        (&["set laststatus=1"], &[74, 73], &[74, 148]),
        (&["set laststatus=0"], &[74, 74], &[74]),
        (&["set laststatus=3"], &[74, 73], &[148]),
        // a window that becomes the only one gets the line of its status
        // line, and gives it back when it is split
        (&["set laststatus=1", "only"], &[149], &[]),
        (&["split"], &[74, 73], &[74, 148]),
        (&["close"], &[149], &[]),
        (&["new"], &[74, 73], &[74, 148]),
        (&["only", "set laststatus=0", "new"], &[74, 74], &[74]),
        (&["only", "vsplit"], &[149, 149], &[]),
        (&["set laststatus=1"], &[148, 148], &[148]),
        (&["set laststatus=3"], &[148, 148], &[148]),
    ];
    let keys: Vec<String> = steps.iter().map(|(lines, ..)| ex(lines)).collect();
    let step = std::cell::Cell::new(0);
    let check = |app: &Application| {
        let (lines, heights, status) = steps[step.replace(step.get() + 1)];
        let message = app.editor.get_status().map(|(message, _)| message.as_ref());
        assert!(!message.is_some_and(|m| m.starts_with('E')), "{lines:?}");
        let expected = (heights.to_vec(), status.to_vec());
        assert_eq!(heights_and_status_lines(app), expected, "{lines:?}");
        let screen = app.screen();
        match lines {
            // the one status line is as wide as the screen and names one
            // window, and the status line between the windows is a line
            ["set laststatus=3"] if heights.len() == 2 && heights[0] == 74 => {
                assert_eq!(screen[74], "─".repeat(120));
            }
            ["set laststatus=3"] if heights.len() == 2 => {
                assert_eq!(screen[148].matches("[scratch]").count(), 1);
                assert!(!screen[148].contains('│'), "{:?}", screen[148]);
                assert!(screen[147].contains('│'), "{:?}", screen[147]);
            }
            ["set laststatus=1"] if heights == [148, 148] => {
                assert_eq!(screen[148].matches("[scratch]").count(), 2);
            }
            _ => {}
        }
    };
    let mut app = app()?;
    let sequences = keys
        .iter()
        .map(|keys| (Some(keys.as_str()), Some(&check as &dyn Fn(&Application))))
        .collect();
    test_key_sequences(&mut app, sequences, false).await?;
    assert_eq!(step.get(), steps.len());
    Ok(())
}

/// As in the Oracle: the tab line takes the first line of the screen from
/// the windows. `showtabline=0` never shows it, 1 while there are two tab
/// pages or more, and every other value always.
#[tokio::test(flavor = "multi_thread")]
async fn showtabline_takes_the_first_line_of_the_screen_from_the_windows() -> anyhow::Result<()> {
    // where the text of the window starts, how high it is, and whether the
    // first line of the screen names a buffer
    let steps: &[(&[&str], (u16, u16, bool))] = &[
        (&["set showtabline?"], (0, 148, false)),
        (&["set showtabline=2"], (1, 147, true)),
        (&["set showtabline=0"], (0, 148, false)),
        (&["set showtabline=3"], (1, 147, true)),
        (&["set showtabline=1"], (0, 148, false)),
        (&["set showtabline=-1"], (1, 147, true)),
        (&["set showtabline=1", "tabnew"], (1, 147, true)),
        (&["set showtabline=0"], (0, 148, false)),
    ];
    let keys: Vec<String> = steps.iter().map(|(lines, _)| ex(lines)).collect();
    let step = std::cell::Cell::new(0);
    let check = |app: &Application| {
        let (lines, expected) = steps[step.replace(step.get() + 1)];
        let message = app.editor.get_status().map(|(message, _)| message.as_ref());
        assert!(!message.is_some_and(|m| m.starts_with('E')), "{lines:?}");
        let area = text_areas(app)[0];
        let named = app.screen()[0].contains("[No Name]");
        assert_eq!((area.y, area.height, named), expected, "{lines:?}");
    };
    let mut app = app()?;
    let sequences = keys
        .iter()
        .map(|keys| (Some(keys.as_str()), Some(&check as &dyn Fn(&Application))))
        .collect();
    test_key_sequences(&mut app, sequences, false).await?;
    assert_eq!(step.get(), steps.len());
    Ok(())
}
