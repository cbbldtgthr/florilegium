use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use jiff::civil::Date;

use florilegium::add::{AddReport, add};
use florilegium::archive::Archive;
use florilegium::author::change as author_change;
use florilegium::author::list::authors;
use florilegium::browse;
use florilegium::calibre::db::Library;
use florilegium::check::check;
use florilegium::config::Config;
use florilegium::derive::books::How;
use florilegium::derive::{BookOutcome, DeriveReport, derive_calibre};
use florilegium::highlights::highlights;
use florilegium::id::{EntryKind, key_v1};
use florilegium::ingest::{
    BookReport, CalibreIngestReport, IngestReport, ingest_calibre, ingest_clippings,
};
use florilegium::kindle::parse::{RawClipping, parse};
use florilegium::kindle::replay::replay;
use florilegium::list::list;
use florilegium::merge_books::merge_books;
use florilegium::note::{Change, note};
use florilegium::period::{Period, parse_day};
use florilegium::push::{PushOptions, PushReport, calibre_debug, push, running_calibre_processes};
use florilegium::references::{Kind, references};
use florilegium::resolve::{Clipping, Lookup, Resolved, Resolver};
use florilegium::short_title::{self, short_title};
use florilegium::source::connect::{connect, disconnect, suggest};
use florilegium::source::remove::remove;
use florilegium::source::{Change as SourceChange, Stores, add::add as add_sources, edit::edit};
use florilegium::sources::{Sources, is_source_id};
use florilegium::stats::stats;

#[derive(Parser)]
#[command(version, about = "A permanent, citable archive of reading highlights")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
struct PeriodArgs {
    /// First day, YYYY-MM-DD, in the config's [kindle] timezone
    #[arg(long, value_parser = parse_day)]
    since: Option<Date>,
    /// Last day, included, YYYY-MM-DD
    #[arg(long, value_parser = parse_day)]
    until: Option<Date>,
    /// Settings file; defaults to config.toml in the archive, if present
    #[arg(long)]
    config: Option<PathBuf>,
}

impl PeriodArgs {
    fn period(&self, archive: &Path) -> Result<Period, String> {
        let config = Config::load(self.config.as_deref(), archive)?;
        Period::new(&config.parse_config().timezone, self.since, self.until)
    }
}

#[derive(Subcommand)]
enum Command {
    /// Parse a My Clippings.txt and summarise what it holds, without writing anything
    InspectClippings {
        /// Path to My Clippings.txt
        #[arg(env = "FLOR_CLIPPINGS")]
        clippings: PathBuf,
        /// List the entries of books whose title line contains this text
        #[arg(long)]
        book: Option<String>,
        /// Archive directory, for the settings in its config.toml
        #[arg(long, env = "FLOR_ARCHIVE")]
        archive: Option<PathBuf>,
        /// Settings file; defaults to config.toml in the archive, if present
        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Replay a My Clippings.txt and merge it into the archive by identity
    IngestClippings {
        /// Path to My Clippings.txt
        #[arg(env = "FLOR_CLIPPINGS")]
        clippings: PathBuf,
        /// Archive directory: a folder of its own, in a private repository
        #[arg(long, env = "FLOR_ARCHIVE")]
        archive: PathBuf,
        /// Settings file; defaults to config.toml in the archive, if present
        #[arg(long)]
        config: Option<PathBuf>,
        /// Report what would change without writing anything
        #[arg(long)]
        dry_run: bool,
    },
    /// Dump a calibre book's raw annotation rows as JSON, without writing anything
    InspectCalibre {
        /// calibre library root (the folder holding metadata.db)
        #[arg(long, env = "FLOR_CALIBRE_LIBRARY")]
        library: PathBuf,
        /// calibre's numeric book ID
        #[arg(long)]
        book: i64,
    },
    /// Read calibre's viewer highlights (EPUB) into the archive by identity
    IngestCalibre {
        /// Archive directory: a folder of its own, in a private repository
        #[arg(long, env = "FLOR_ARCHIVE")]
        archive: PathBuf,
        /// calibre library root; defaults to [calibre] library in config.toml
        #[arg(long, env = "FLOR_CALIBRE_LIBRARY")]
        library: Option<PathBuf>,
        /// Settings file; defaults to config.toml in the archive, if present
        #[arg(long)]
        config: Option<PathBuf>,
        /// Only these calibre book IDs (repeatable)
        #[arg(long)]
        book: Vec<i64>,
        /// Report what would change without writing anything
        #[arg(long)]
        dry_run: bool,
    },
    /// Work out where each Kindle highlight sits in calibre's EPUB and record
    /// it in the archive (derived data only; never touches native entries)
    DeriveCalibre {
        /// Archive directory
        #[arg(long, env = "FLOR_ARCHIVE")]
        archive: PathBuf,
        /// calibre library root; defaults to [calibre] library in config.toml
        #[arg(long, env = "FLOR_CALIBRE_LIBRARY")]
        library: Option<PathBuf>,
        /// Settings file; defaults to config.toml in the archive, if present
        #[arg(long)]
        config: Option<PathBuf>,
        /// Also recompute exact, approximate and ambiguous entries
        #[arg(long)]
        rederive: bool,
        /// Only these archive book files (repeatable)
        #[arg(long)]
        book: Vec<String>,
        /// Report what would change without writing anything
        #[arg(long)]
        dry_run: bool,
    },
    /// Write the archive's highlights into calibre's EPUBs (backs up
    /// metadata.db first; calibre and its viewer must be closed)
    PushCalibre {
        /// Archive directory
        #[arg(long, env = "FLOR_ARCHIVE")]
        archive: PathBuf,
        /// calibre library root; defaults to [calibre] library in config.toml
        #[arg(long, env = "FLOR_CALIBRE_LIBRARY")]
        library: Option<PathBuf>,
        /// Settings file; defaults to config.toml in the archive, if present
        #[arg(long)]
        config: Option<PathBuf>,
        /// Also push these match kinds: approximate, ambiguous
        #[arg(long, value_delimiter = ',')]
        include: Vec<String>,
        /// Confirm that calibre and its viewer are closed; required to write
        #[arg(long)]
        calibre_closed: bool,
        /// Show what would be written without writing anything
        #[arg(long)]
        dry_run: bool,
    },
    /// Join two book files that are one book: KEEP gains ABSORB's entries and
    /// keys, and ABSORB's file is deleted
    MergeBooks {
        /// Book file that survives (keeps its name, title and authors)
        keep: String,
        /// Book file whose entries and keys move into KEEP
        absorb: String,
        /// Archive directory
        #[arg(long, env = "FLOR_ARCHIVE")]
        archive: PathBuf,
        /// Report what would change without writing anything
        #[arg(long)]
        dry_run: bool,
    },
    /// Print every live entry on one tab-separated line (ID, book, chapter,
    /// text, note), for searching; `just find` picks one with fzf
    List {
        /// Archive directory
        #[arg(long, env = "FLOR_ARCHIVE")]
        archive: PathBuf,
    },
    /// Count highlights per day, and how many have a note, in total and
    /// per book. Days are in the config's [kindle] timezone (default
    /// Africa/Johannesburg)
    Stats {
        /// Archive directory
        #[arg(long, env = "FLOR_ARCHIVE")]
        archive: PathBuf,
        #[command(flatten)]
        period: PeriodArgs,
        /// Leave out the daily counts, for a short answer
        #[arg(long)]
        no_days: bool,
        /// One JSON object in a stable, versioned shape for other tools
        #[arg(long)]
        json: bool,
    },
    /// List the highlights `stats` counts, by book: day, ID, chapter, text and
    /// note
    Highlights {
        /// Archive directory
        #[arg(long, env = "FLOR_ARCHIVE")]
        archive: PathBuf,
        #[command(flatten)]
        period: PeriodArgs,
        /// Only this book: its `file` or `id` as `stats --json` gives it, or its
        /// whole title (repeatable)
        #[arg(long)]
        book: Vec<String>,
        /// Only highlights that have a note
        #[arg(long)]
        with_note: bool,
        /// One JSON object in a stable, versioned shape for other tools
        #[arg(long)]
        json: bool,
    },
    /// Make a page to read the highlights in: by book, in the order of the
    /// book, with the notes that cite each one. It is one HTML file that holds
    /// everything, sends nothing and changes nothing. Prints where it is
    Browse {
        /// Archive directory
        #[arg(long, env = "FLOR_ARCHIVE")]
        archive: PathBuf,
        /// The folder of Markdown notes to search for citations
        #[arg(long, env = "FLOR_NOTES")]
        notes: Option<PathBuf>,
        /// calibre library root, to open books from the page and show those
        /// that have notes but no highlights; defaults to [calibre] library in config.toml
        #[arg(long, env = "FLOR_CALIBRE_LIBRARY")]
        library: Option<PathBuf>,
        /// The file to make [default: florilegium/browse.html in
        /// $XDG_CACHE_HOME or ~/.cache]
        #[arg(long, value_name = "FILE", conflicts_with = "json")]
        out: Option<PathBuf>,
        /// Show it in the browser
        #[arg(long, conflicts_with = "json")]
        open: bool,
        /// Settings file; defaults to config.toml in the archive, if present
        #[arg(long)]
        config: Option<PathBuf>,
        /// Print what the page shows instead, as one JSON object in a stable,
        /// versioned shape
        #[arg(long)]
        json: bool,
    },
    /// Validate the archive; exits 1 if anything is wrong
    Check {
        /// Archive directory
        #[arg(long, env = "FLOR_ARCHIVE")]
        archive: PathBuf,
    },
    /// Look up an entry by ID or alias. Exits 0 if found, 2 if it was deleted,
    /// 1 if unknown
    Resolve {
        /// Entry IDs, or any alias they have had (an ID may start with `-`)
        #[arg(required = true)]
        ids: Vec<String>,
        /// Archive directory
        #[arg(long, env = "FLOR_ARCHIVE")]
        archive: PathBuf,
        /// One JSON object per ID, per line, in the stable clipping shape
        /// other tools integrate against
        #[arg(long, conflicts_with = "raw")]
        json: bool,
        /// One JSON line per ID holding the raw archive entry (internal; may
        /// change between versions)
        #[arg(long)]
        raw: bool,
        /// Also give a deleted entry's content
        #[arg(long)]
        show_deleted: bool,
    },
    /// Add quotes that no reader recorded, and get an ID for each. Reads one
    /// JSON object per line: `source` (as `sources` gives it), `text`, `date`
    /// (a day, or null if unknown), and optionally `note`, and `before` or
    /// `after`, the words around a passage that is in the book more than once.
    /// The text has to be in the source, or the quote is refused. A passage the
    /// archive has already keeps its ID. Exits 1 if a quote is refused, a line
    /// can't be used or a note conflicts
    Add {
        /// The file with the quotes; `-` reads standard input
        #[arg(default_value = "-")]
        file: PathBuf,
        /// Archive directory
        #[arg(long, env = "FLOR_ARCHIVE")]
        archive: PathBuf,
        /// calibre library root, only read, to check each quote against its
        /// source; defaults to [calibre] library in config.toml
        #[arg(long, env = "FLOR_CALIBRE_LIBRARY")]
        library: Option<PathBuf>,
        /// Settings file; defaults to config.toml in the archive, if present
        #[arg(long)]
        config: Option<PathBuf>,
        /// Report what would change, IDs included, without writing anything
        #[arg(long)]
        dry_run: bool,
        /// One JSON object per quote, per line, in a stable, versioned shape
        /// for other tools
        #[arg(long)]
        json: bool,
    },
    /// Show the note on an entry, or change it in the archive, where imports
    /// then leave it alone. `-` as TEXT reads standard input. Exits 1 if there
    /// is a different note already and neither --replace nor --join was given
    Note {
        /// The entry's ID, or any alias it has had (may start with `-`)
        id: String,
        /// Give it this note, if it has none
        #[arg(
            long,
            value_name = "TEXT",
            allow_hyphen_values = true,
            group = "change"
        )]
        add: Option<String>,
        /// Give it this note instead of the one it has
        #[arg(
            long,
            value_name = "TEXT",
            allow_hyphen_values = true,
            group = "change"
        )]
        replace: Option<String>,
        /// Put this below the note it has
        #[arg(
            long,
            value_name = "TEXT",
            allow_hyphen_values = true,
            group = "change"
        )]
        join: Option<String>,
        /// Take its note away
        #[arg(long, group = "change")]
        remove: bool,
        /// Archive directory
        #[arg(long, env = "FLOR_ARCHIVE")]
        archive: PathBuf,
        /// Report what would change without writing anything
        #[arg(long)]
        dry_run: bool,
        /// One JSON object in a stable, versioned shape for other tools
        #[arg(long)]
        json: bool,
    },
    /// List every source a note can cite, in the archive or in calibre, with or
    /// without highlights: ID, title, authors, a link ready to paste, short
    /// title and kind. With IDs, look those up; exits 1 if any is unknown
    Sources {
        /// Sources' IDs, as links to them have
        ids: Vec<String>,
        /// Only those calibre doesn't have
        #[arg(long, conflicts_with = "ids")]
        inbox: bool,
        /// Only this kind, such as book or video (repeatable)
        #[arg(long, conflicts_with = "ids")]
        kind: Vec<String>,
        /// Archive directory
        #[arg(long, env = "FLOR_ARCHIVE")]
        archive: PathBuf,
        /// calibre library root; defaults to [calibre] library in config.toml
        #[arg(long, env = "FLOR_CALIBRE_LIBRARY")]
        library: Option<PathBuf>,
        /// Settings file; defaults to config.toml in the archive, if present
        #[arg(long)]
        config: Option<PathBuf>,
        /// One JSON object per source, per line, in a stable, versioned shape
        /// for other tools
        #[arg(long)]
        json: bool,
    },
    /// Keep the archive's own record of sources: add those calibre doesn't have
    /// yet, correct them, connect them to calibre later, or take them out
    Source {
        #[command(subcommand)]
        command: SourceCommand,
    },
    /// List every author with a record, or look up IDs
    Authors {
        /// Authors' IDs, as links to them have
        ids: Vec<String>,
        /// Only this kind, such as person or channel (repeatable)
        #[arg(long, conflicts_with = "ids")]
        kind: Vec<String>,
        #[command(flatten)]
        stores: StoreArgs,
    },
    /// Keep a record of each author, so that a note can link to them: collect them
    /// from the sources, add, correct, join or take them out
    Author {
        #[command(subcommand)]
        command: AuthorCommand,
    },
    /// Show the short title citations use for a source, or change it. The full
    /// title stays too. Exits 1 if another source goes by that name already
    ShortTitle {
        /// The source's ID
        id: String,
        /// Call it this from now on
        #[arg(
            long,
            value_name = "TEXT",
            allow_hyphen_values = true,
            group = "change"
        )]
        set: Option<String>,
        /// Go back to its full title
        #[arg(long, group = "change")]
        remove: bool,
        /// Archive directory
        #[arg(long, env = "FLOR_ARCHIVE")]
        archive: PathBuf,
        /// calibre library root, only read; defaults to [calibre] library in
        /// config.toml
        #[arg(long, env = "FLOR_CALIBRE_LIBRARY")]
        library: Option<PathBuf>,
        /// Settings file; defaults to config.toml in the archive, if present
        #[arg(long)]
        config: Option<PathBuf>,
        /// Report what would change without writing anything
        #[arg(long)]
        dry_run: bool,
        /// One JSON object in a stable, versioned shape for other tools
        #[arg(long)]
        json: bool,
    },
    /// Find every place in a folder of Markdown notes that refers to a source
    /// (links to it, and highlights cited from it), to an author or to one highlight
    References {
        /// A source's ID, an author's or a highlight's (may start with `-`)
        id: String,
        /// For an author: also what refers to any of their sources
        #[arg(long = "sources")]
        of_sources: bool,
        /// The folder of notes; read as it is now, folders inside it included
        #[arg(long, env = "FLOR_NOTES")]
        notes: PathBuf,
        /// Archive directory
        #[arg(long, env = "FLOR_ARCHIVE")]
        archive: PathBuf,
        /// calibre library root, to know sources without highlights; defaults
        /// to [calibre] library in config.toml
        #[arg(long, env = "FLOR_CALIBRE_LIBRARY")]
        library: Option<PathBuf>,
        /// Settings file; defaults to config.toml in the archive, if present
        #[arg(long)]
        config: Option<PathBuf>,
        /// One JSON object in a stable, versioned shape for other tools
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum AuthorCommand {
    /// Give every author named by a source in the archive or calibre a record,
    /// and so an ID and a link. Those that have one stay as they are
    Collect {
        /// Report what would change, IDs included, without writing anything
        #[arg(long)]
        dry_run: bool,
        #[command(flatten)]
        stores: StoreArgs,
    },
    /// Add authors, also without a source. Reads one JSON object per line:
    /// `name`, and optionally `other_names` (a list), `kind` (person, channel,
    /// organisation...) and `created` (the day you first noted them; today if
    /// left out, null if unknown). For another author with a name that is taken,
    /// give `"new": true` and the `sources` (IDs) where it means this one.
    /// Exits 1 if a line needs attention
    Add {
        /// The file with the authors; `-` reads standard input
        #[arg(default_value = "-")]
        file: PathBuf,
        /// Report what would change, IDs included, without writing anything
        #[arg(long)]
        dry_run: bool,
        #[command(flatten)]
        stores: StoreArgs,
    },
    /// Correct authors. Reads one JSON object per line: the author's `id`, and
    /// the fields to change, as `add` takes them; null takes one away. The ID
    /// stays, and a replaced name still leads here. Exits 1 if a line needs
    /// attention
    Edit {
        /// The file with the changes; `-` reads standard input
        #[arg(default_value = "-")]
        file: PathBuf,
        /// Report what would change without writing anything
        #[arg(long)]
        dry_run: bool,
        #[command(flatten)]
        stores: StoreArgs,
    },
    /// Make two authors one. The first keeps its ID and name; the other's lead
    /// to it too. Without IDs, suggest which names may be one author's
    Join {
        /// The author to keep
        #[arg(requires = "other")]
        id: Option<String>,
        /// The author that becomes part of it
        other: Option<String>,
        /// Report what would change without writing anything
        #[arg(long)]
        dry_run: bool,
        #[command(flatten)]
        stores: StoreArgs,
    },
    /// Take out an author that no source names and no note links to; otherwise
    /// they stay, and it exits 1
    Remove {
        /// The author's ID
        id: String,
        /// The folder of Markdown notes to search for links first
        #[arg(long, env = "FLOR_NOTES")]
        notes: PathBuf,
        /// Report what would change without writing anything
        #[arg(long)]
        dry_run: bool,
        #[command(flatten)]
        stores: StoreArgs,
    },
}

/// Where sources are kept and looked up.
#[derive(Args)]
struct StoreArgs {
    /// Archive directory
    #[arg(long, env = "FLOR_ARCHIVE")]
    archive: PathBuf,
    /// calibre library root, only read; defaults to [calibre] library in
    /// config.toml
    #[arg(long, env = "FLOR_CALIBRE_LIBRARY")]
    library: Option<PathBuf>,
    /// Settings file; defaults to config.toml in the archive, if present
    #[arg(long)]
    config: Option<PathBuf>,
    /// One JSON object per result, per line, in a stable, versioned shape for
    /// other tools
    #[arg(long)]
    json: bool,
}

#[derive(Subcommand)]
enum SourceCommand {
    /// Add sources, and get an ID and a link for each. Reads one JSON object per
    /// line: `title`, and optionally `kind` (book, video, article...),
    /// `subtitle`, `authors` (a list), `published`, `first_published`, `isbn`,
    /// `youtube`, `url` and `created` (the day you first noted it; today if left
    /// out, null if unknown). One with a known ISBN, video or address gives the
    /// source there is. If only its name is like another's, it isn't added;
    /// use that source, or give `"new": true`. Exits 1 if a line needs attention
    Add {
        /// The file with the sources; `-` reads standard input
        #[arg(default_value = "-")]
        file: PathBuf,
        /// Report what would change, IDs included, without writing anything
        #[arg(long)]
        dry_run: bool,
        #[command(flatten)]
        stores: StoreArgs,
    },
    /// Correct sources. Reads one JSON object per line: the source's `id`, and
    /// the fields to change, as `add` takes them; null takes one away. The ID
    /// stays. Exits 1 if a line needs attention
    Edit {
        /// The file with the changes; `-` reads standard input
        #[arg(default_value = "-")]
        file: PathBuf,
        /// Report what would change without writing anything
        #[arg(long)]
        dry_run: bool,
        #[command(flatten)]
        stores: StoreArgs,
    },
    /// Say which calibre book a source is. It keeps its ID, and calibre's leads
    /// to it too. Without IDs, suggest what each source in the inbox could be
    Connect {
        /// The source's ID
        #[arg(requires = "to")]
        id: Option<String>,
        /// The calibre book's UUID, as the suggestions give it
        to: Option<String>,
        /// Report what would change without writing anything
        #[arg(long)]
        dry_run: bool,
        #[command(flatten)]
        stores: StoreArgs,
    },
    /// Undo a wrong connection to calibre, for a source without highlights
    Disconnect {
        /// The source's ID
        id: String,
        /// Report what would change without writing anything
        #[arg(long)]
        dry_run: bool,
        #[command(flatten)]
        stores: StoreArgs,
    },
    /// Take out a source added by mistake. One that has highlights, is in
    /// calibre or is linked to from a note stays; exits 1 then
    Remove {
        /// The source's ID
        id: String,
        /// The folder of Markdown notes to search for links first
        #[arg(long, env = "FLOR_NOTES")]
        notes: PathBuf,
        /// Report what would change without writing anything
        #[arg(long)]
        dry_run: bool,
        #[command(flatten)]
        stores: StoreArgs,
    },
}

fn main() -> ExitCode {
    match Cli::parse_from(florilegium::resolve::ids_after_double_dash(
        std::env::args().collect(),
    ))
    .command
    {
        Command::InspectClippings {
            clippings,
            book,
            archive,
            config,
        } => inspect_clippings(
            &clippings,
            book.as_deref(),
            archive.as_deref(),
            config.as_deref(),
        ),
        Command::IngestClippings {
            clippings,
            archive,
            config,
            dry_run,
        } => run_ingest(&clippings, &archive, config.as_deref(), dry_run),
        Command::InspectCalibre { library, book } => run_inspect_calibre(&library, book),
        Command::IngestCalibre {
            archive,
            library,
            config,
            book,
            dry_run,
        } => run_ingest_calibre(
            &archive,
            library.as_deref(),
            config.as_deref(),
            &book,
            dry_run,
        ),
        Command::DeriveCalibre {
            archive,
            library,
            config,
            rederive,
            book,
            dry_run,
        } => run_derive(
            &archive,
            library.as_deref(),
            config.as_deref(),
            rederive,
            &book,
            dry_run,
        ),
        Command::PushCalibre {
            archive,
            library,
            config,
            include,
            calibre_closed,
            dry_run,
        } => run_push(
            &archive,
            library.as_deref(),
            config.as_deref(),
            &include,
            calibre_closed,
            dry_run,
        ),
        Command::MergeBooks {
            keep,
            absorb,
            archive,
            dry_run,
        } => run_merge_books(&archive, &keep, &absorb, dry_run),
        Command::List { archive } => match list(&archive) {
            Ok(lines) => {
                use std::io::Write;
                let mut out = std::io::stdout().lock();
                for l in lines {
                    // A closed pipe (fzf exiting early) just ends the listing.
                    if writeln!(out, "{l}").is_err() {
                        break;
                    }
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        },
        Command::Stats {
            archive,
            period,
            no_days,
            json,
        } => run_stats(&archive, &period, no_days, json),
        Command::Highlights {
            archive,
            period,
            book,
            with_note,
            json,
        } => run_highlights(&archive, &period, &book, with_note, json),
        Command::Browse {
            archive,
            notes,
            library,
            out,
            open,
            config,
            json,
        } => match run_browse(&archive, notes, library, out, open, config.as_deref(), json) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        },
        Command::Check { archive } => run_check(&archive),
        Command::Resolve {
            ids,
            archive,
            json,
            raw,
            show_deleted,
        } => run_resolve(&ids, &archive, json, raw, show_deleted),
        Command::Add {
            file,
            archive,
            library,
            config,
            dry_run,
            json,
        } => run_add(&file, &archive, library, config.as_deref(), dry_run, json),
        Command::Note {
            id,
            add,
            replace,
            join,
            remove,
            archive,
            dry_run,
            json,
        } => {
            let change = add
                .map(Change::Add)
                .or(replace.map(Change::Replace))
                .or(join.map(Change::Join))
                .or(remove.then_some(Change::Remove));
            run_note(&id, change, &archive, dry_run, json)
        }
        Command::Sources {
            ids,
            inbox,
            kind,
            archive,
            library,
            config,
            json,
        } => {
            let only = (inbox, kind.as_slice());
            run_sources(&ids, only, &archive, library, config.as_deref(), json)
        }
        Command::Source { command } => run_source(command).unwrap_or_else(|e| {
            eprintln!("{e}");
            ExitCode::FAILURE
        }),
        Command::Authors { ids, kind, stores } => {
            run_authors(&ids, &kind, &stores).unwrap_or_else(|e| {
                eprintln!("{e}");
                ExitCode::FAILURE
            })
        }
        Command::Author { command } => run_author(command).unwrap_or_else(|e| {
            eprintln!("{e}");
            ExitCode::FAILURE
        }),
        Command::ShortTitle {
            id,
            set,
            remove,
            archive,
            library,
            config,
            dry_run,
            json,
        } => {
            let change = set
                .map(short_title::Change::Set)
                .or(remove.then_some(short_title::Change::Remove));
            let result = Config::load(config.as_deref(), &archive).and_then(|config| {
                let library = library.or(config.calibre.library);
                run_short_title(&id, change, &archive, library.as_deref(), dry_run, json)
            });
            result.unwrap_or_else(|e| {
                eprintln!("{e}");
                ExitCode::FAILURE
            })
        }
        Command::References {
            id,
            of_sources,
            notes,
            archive,
            library,
            config,
            json,
        } => {
            let what = (id.as_str(), of_sources);
            run_references(what, &notes, &archive, library, config.as_deref(), json)
        }
    }
}

fn run_inspect_calibre(library: &Path, book: i64) -> ExitCode {
    let rows = Library::open(library).and_then(|lib| lib.annotations(&[book]));
    match rows {
        Ok(rows) => {
            let out: Vec<serde_json::Value> = rows
                .iter()
                .map(|r| {
                    serde_json::json!({
                        "id": r.id, "book": r.book, "format": r.format,
                        "user_type": r.user_type, "user": r.user,
                        "annot_type": r.annot_type, "annot_id": r.annot_id,
                        "annot_data": match &r.data { Ok(v) => v.clone(), Err(e) => serde_json::json!({"unparseable": e}) },
                    })
                })
                .collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&out).expect("values serialise")
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn run_ingest_calibre(
    archive: &Path,
    library: Option<&Path>,
    config: Option<&Path>,
    books: &[i64],
    dry_run: bool,
) -> ExitCode {
    let result = Config::load(config, archive).and_then(|config| {
        let library = library
            .map(Path::to_path_buf)
            .or(config.calibre.library)
            .ok_or("no calibre library: pass --library or set [calibre] library in config.toml")?;
        ingest_calibre(&library, archive, books, dry_run)
    });
    match result {
        Ok(r) => {
            print_calibre_ingest(&r, dry_run);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn print_calibre_ingest(r: &CalibreIngestReport, dry_run: bool) {
    print_book_reports(&r.books, &r.saved, dry_run);
    let read: Vec<String> = r.formats.iter().map(|(f, n)| format!("{n} {f}")).collect();
    if !read.is_empty() {
        println!("\nRead viewer highlights: {}", read.join(", "));
    }
    let not_writable: usize = r
        .formats
        .iter()
        .filter(|(f, _)| *f != florilegium::calibre::WRITABLE_FORMAT)
        .map(|(_, n)| n)
        .sum();
    if not_writable > 0 {
        println!(
            "  {not_writable} are on formats other than {0}; derive-calibre places them in the book's {0} too.",
            florilegium::calibre::WRITABLE_FORMAT
        );
    }
    if !r.warnings.is_empty() {
        println!("\nWarnings ({}):", r.warnings.len());
        for w in &r.warnings {
            println!("  {w}");
        }
    }
    if !r.possible_duplicates.is_empty() {
        println!("\nPossibly the same book (same title); merge each pair with merge-books if so:");
        for (calibre, kindle) in &r.possible_duplicates {
            println!("  just merge-books {calibre} {kindle} <archive>");
        }
    }
    println!("\n(skipped {} highlights deleted in calibre)", r.removed);
}

fn run_derive(
    archive: &Path,
    library: Option<&Path>,
    config: Option<&Path>,
    rederive: bool,
    books: &[String],
    dry_run: bool,
) -> ExitCode {
    let result = Config::load(config, archive).and_then(|config| {
        let library = library
            .map(Path::to_path_buf)
            .or(config.calibre.library.clone())
            .ok_or("no calibre library: pass --library or set [calibre] library in config.toml")?;
        derive_calibre(
            &library,
            archive,
            &config.derive_config(),
            rederive,
            books,
            dry_run,
        )
    });
    match result {
        Ok(r) => {
            print_derive(&r, dry_run);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn print_derive(r: &DeriveReport, dry_run: bool) {
    let mut totals: BTreeMap<&str, usize> = BTreeMap::new();
    for b in &r.books {
        for (k, n) in &b.counts {
            *totals.entry(k.as_str()).or_default() += n;
        }
    }
    let summary: Vec<String> = totals.iter().map(|(k, n)| format!("{n} {k}")).collect();
    println!(
        "{} books derived: {}",
        r.books.len(),
        if summary.is_empty() {
            "nothing to do".into()
        } else {
            summary.join(", ")
        }
    );
    let verb = if dry_run { "would write" } else { "wrote" };
    println!(
        "files: {verb} {} changed; {} unchanged",
        r.saved.updated.len(),
        r.saved.unchanged
    );

    let mut sections: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for b in &r.books {
        let counts: Vec<String> = b.counts.iter().map(|(k, n)| format!("{n} {k}")).collect();
        let (section, line) = match &b.outcome {
            BookOutcome::Matched { calibre_title, how } => {
                let how = match how {
                    How::AlreadyLinked => "linked".to_string(),
                    How::Override => "override".to_string(),
                    How::Fuzzy(s) => format!("matched {s:.2}"),
                };
                (
                    "1 Matched",
                    format!(
                        "{}  ->  {calibre_title} ({how}): {}",
                        b.file_name,
                        counts.join(", ")
                    ),
                )
            }
            BookOutcome::NoEpub { calibre_title } => (
                "2 No EPUB in calibre (convert it to EPUB)",
                format!("{}  ->  {calibre_title}", b.file_name),
            ),
            BookOutcome::NoCalibreBook { candidates } => {
                let mut line = format!("{}  ({})", b.file_name, b.title);
                for c in candidates.iter().filter(|c| c.score > 0.0) {
                    let epub = if c.has_epub { "" } else { ", no EPUB" };
                    line.push_str(&format!(
                        "\n      {:.2} {} (#{}{epub})",
                        c.score, c.title, c.calibre_id
                    ));
                    if let (Some(u), Some(t), true) = (&c.uuid, &b.kindle_title, c.score >= 0.25) {
                        line.push_str(&format!(
                            "\n           override: {t:?}: {{\"calibre_uuid\": {u:?}}}"
                        ));
                    }
                }
                (
                    "3 No calibre book (copy an override line into book-overrides.json if one is right)",
                    line,
                )
            }
            BookOutcome::Gone { calibre_uuid } => (
                "4 calibre book no longer in the library",
                format!("{}  ({calibre_uuid})", b.file_name),
            ),
            BookOutcome::UnreadableEpub { error } => {
                ("5 Unreadable EPUB", format!("{}: {error}", b.file_name))
            }
            BookOutcome::ClaimedByOtherFile {
                calibre_title,
                other_file,
            } => (
                "6 Already has its own archive file (merge first, then derive again)",
                format!(
                    "just merge-books {other_file} {} <archive>   # {calibre_title}",
                    b.file_name
                ),
            ),
        };
        sections.entry(section).or_default().push(line);
    }
    for (section, lines) in sections {
        println!("\n{}:", &section[2..]);
        for l in lines {
            println!("  {l}");
        }
    }
}

fn run_push(
    archive: &Path,
    library: Option<&Path>,
    config: Option<&Path>,
    include: &[String],
    calibre_closed: bool,
    dry_run: bool,
) -> ExitCode {
    let mut options = PushOptions::default();
    for kind in include {
        match kind.as_str() {
            "approximate" => options.include_approximate = true,
            "ambiguous" => options.include_ambiguous = true,
            other => {
                eprintln!("--include takes approximate and/or ambiguous, not {other:?}");
                return ExitCode::FAILURE;
            }
        }
    }
    if !dry_run {
        if !calibre_closed {
            eprintln!(
                "push writes to calibre's metadata.db: close calibre and its viewer, then pass --calibre-closed (or use --dry-run)"
            );
            return ExitCode::FAILURE;
        }
        let running = running_calibre_processes();
        if !running.is_empty() {
            eprintln!(
                "calibre is still running ({}); close it and try again",
                running.join(", ")
            );
            return ExitCode::FAILURE;
        }
    }
    let result = Config::load(config, archive).and_then(|config| {
        let library = library
            .map(Path::to_path_buf)
            .or(config.calibre.library.clone())
            .ok_or("no calibre library: pass --library or set [calibre] library in config.toml")?;
        let debug = calibre_debug(config.calibre.debug_executable.as_deref());
        push(&library, archive, &options, &debug, dry_run)
    });
    match result {
        Ok(r) => {
            print_push(&r, dry_run);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn print_push(r: &PushReport, dry_run: bool) {
    let p = &r.plan;
    let (added, updated): (usize, usize) = p
        .books
        .iter()
        .map(|b| (b.added, b.updated))
        .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    let verb = if dry_run { "would write" } else { "wrote" };
    println!(
        "{verb} {} books: {added} highlights added, {updated} updated; {} books already up to date",
        p.books.len(),
        p.up_to_date
    );
    if let Some(b) = &r.backup {
        println!("metadata.db backed up to {}", b.display());
    }
    if !p.books.is_empty() {
        println!();
        for b in &p.books {
            println!(
                "  +{} ~{} ={} kept {}  {} (#{})",
                b.added, b.updated, b.unchanged, b.kept, b.title, b.book_id
            );
        }
    }
    if !p.skipped.is_empty() {
        println!("\nNot pushed:");
        for (reason, n) in &p.skipped {
            println!("  {n:5}  {reason}");
        }
    }
}

fn run_merge_books(archive: &Path, keep: &str, absorb: &str, dry_run: bool) -> ExitCode {
    match merge_books(archive, keep, absorb, dry_run) {
        Ok(r) => {
            let verb = if dry_run { "would move" } else { "moved" };
            println!(
                "{verb} {} entries from {} into {}",
                r.moved_entries, r.absorbed, r.kept
            );
            for t in &r.added_kindle_titles {
                println!("  kindle title added: {t}");
            }
            if let Some(u) = &r.took_calibre_uuid {
                println!("  calibre book taken over: {u}");
            }
            let verb = if dry_run { "would delete" } else { "deleted" };
            println!("  {verb} {}", r.saved.removed.join(", "));
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn run_stats(archive: &Path, period: &PeriodArgs, no_days: bool, json: bool) -> ExitCode {
    let s = match period.period(archive).and_then(|p| stats(archive, &p)) {
        Ok(s) if no_days => s.without_days(),
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    if json {
        println!("{}", serde_json::to_string(&s).expect("stats serialise"));
        return ExitCode::SUCCESS;
    }
    let t = &s.total;
    if let Some(days) = &t.days {
        println!("day         highlights  with note");
        for d in days {
            println!("{}  {:>10}  {:>9}", d.day, d.highlights, d.with_note);
        }
        println!();
    }
    println!("highlights  with note  newest      book");
    for b in &s.books {
        let f = &b.figures;
        println!(
            "{:>10}  {:>9}  {:<10}  {}",
            f.highlights,
            f.with_note,
            f.newest_day.as_deref().unwrap_or("undated"),
            b.book.title
        );
    }
    println!();
    println!(
        "highlights:   {} ({} with a note)",
        t.highlights, t.with_note
    );
    println!("undated:      {}", t.undated);
    println!("orphan notes: {}", t.orphan_notes);
    println!(
        "newest:       {}",
        t.newest_day.as_deref().unwrap_or("none")
    );
    println!("time zone:    {}", s.timezone);
    ExitCode::SUCCESS
}

fn run_highlights(
    archive: &Path,
    period: &PeriodArgs,
    books: &[String],
    with_note: bool,
    json: bool,
) -> ExitCode {
    let found = period
        .period(archive)
        .and_then(|p| highlights(archive, &p, books, with_note));
    let h = match found {
        Ok(h) => h,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    if json {
        println!(
            "{}",
            serde_json::to_string(&h).expect("highlights serialise")
        );
        return ExitCode::SUCCESS;
    }
    for b in &h.books {
        println!("{} ({})", b.book.title, b.highlights.len());
        for e in &b.highlights {
            let day = e.day.as_deref().unwrap_or("undated");
            println!("\n  {day}  {}  {}", e.id, e.chapter.join(" > "));
            println!("    {}", e.text.as_deref().unwrap_or(""));
            if let Some(note) = &e.note {
                println!("    note: {note}");
            }
        }
        println!();
    }
    println!("{} highlight(s)", h.count);
    ExitCode::SUCCESS
}

fn run_browse(
    archive: &Path,
    notes: Option<PathBuf>,
    library: Option<PathBuf>,
    out: Option<PathBuf>,
    open: bool,
    config: Option<&Path>,
    json: bool,
) -> Result<(), String> {
    let config = Config::load(config, archive)?;
    let period = Period::new(&config.parse_config().timezone, None, None)?;
    if notes.is_none() {
        eprintln!(
            "no notes folder given, so the page won't show what cites a highlight; pass --notes"
        );
    }
    let library = library.or(config.calibre.library);
    let found = browse::browse(
        archive,
        notes.as_deref(),
        (library.as_deref(), config.calibre.kind_column.as_deref()),
        &period,
        jiff::Timestamp::now(),
    )?;
    if json {
        println!(
            "{}",
            serde_json::to_string(&found).expect("browse serialises")
        );
        return Ok(());
    }
    let out = out.map_or_else(browse::default_path, Ok)?;
    browse::write(&out, &browse::page(&found))?;
    println!("{}", out.display());
    if open {
        let opener = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        let status = std::process::Command::new(opener).arg(&out).status();
        if !status.is_ok_and(|s| s.success()) {
            return Err(format!("{opener} couldn't show it; open the file yourself"));
        }
    }
    Ok(())
}

fn run_check(archive: &Path) -> ExitCode {
    let issues = check(archive);
    if issues.is_empty() {
        println!("{}: no problems found", archive.display());
        return ExitCode::SUCCESS;
    }
    for i in &issues {
        match &i.id {
            Some(id) => println!("{}: {id}: {}", i.file, i.message),
            None => println!("{}: {}", i.file, i.message),
        }
    }
    println!("{} problem(s) found", issues.len());
    ExitCode::FAILURE
}

fn run_resolve(
    ids: &[String],
    archive: &Path,
    json: bool,
    raw: bool,
    show_deleted: bool,
) -> ExitCode {
    let resolver = match Resolver::new(archive) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    // 1 if any ID is unknown or ambiguous, else 2 if any is deleted, else 0.
    let (mut missing, mut deleted) = (false, false);
    for (i, id) in ids.iter().enumerate() {
        let lookup = resolver.lookup(id);
        missing |= matches!(lookup, Lookup::NotFound | Lookup::Ambiguous(_));
        deleted |= matches!(lookup, Lookup::Deleted(_));
        if json {
            let c = Clipping::of(id, &lookup, show_deleted);
            println!(
                "{}",
                serde_json::to_string(&c).expect("clippings serialise")
            );
            continue;
        }
        if raw {
            let (status, r) = match &lookup {
                Lookup::Found(r) => ("found", Some(r)),
                Lookup::Deleted(r) => ("deleted", Some(r)),
                Lookup::NotFound => ("unknown", None),
                Lookup::Ambiguous(_) => ("ambiguous", None),
            };
            let out = serde_json::json!({
                "queried": id,
                "status": status,
                "file": r.map(|r| r.file_name.clone()),
                "entry": r.map(|r| serde_json::to_value(&r.entry).expect("entries serialise")),
            });
            println!("{out}");
            continue;
        }
        if i > 0 {
            println!();
        }
        match &lookup {
            Lookup::Found(r) => print_resolved(r),
            Lookup::Deleted(r) => {
                println!(
                    "{id} resolves to {}, which was deleted ({})",
                    r.canonical_id(),
                    r.file_name
                );
                if show_deleted {
                    print_resolved(r);
                }
            }
            Lookup::NotFound => eprintln!("{id}: no entry has this ID or alias"),
            Lookup::Ambiguous(holders) => {
                eprintln!(
                    "{id} is claimed by several entries (run check): {}",
                    holders.join("; ")
                )
            }
        }
    }
    if missing {
        ExitCode::FAILURE
    } else if deleted {
        ExitCode::from(2)
    } else {
        ExitCode::SUCCESS
    }
}

fn read_stdin() -> Result<String, String> {
    std::io::read_to_string(std::io::stdin())
        .map_err(|e| format!("cannot read standard input: {e}"))
}

/// A file's text, or standard input for `-`.
fn read_input(file: &Path) -> Result<String, String> {
    if file == Path::new("-") {
        return read_stdin();
    }
    std::fs::read_to_string(file).map_err(|e| format!("cannot read {}: {e}", file.display()))
}

fn run_add(
    file: &Path,
    archive: &Path,
    library: Option<PathBuf>,
    config: Option<&Path>,
    dry_run: bool,
    json: bool,
) -> ExitCode {
    let result = Config::load(config, archive).and_then(|config| {
        let input = read_input(file)?;
        let library = library.or(config.calibre.library.clone());
        add(&input, archive, library.as_deref(), &config, dry_run)
    });
    let AddReport { quotes, warnings } = match result {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    for w in &warnings {
        eprintln!("warning: {w}");
    }
    for q in &quotes {
        if json {
            println!("{}", serde_json::to_string(q).expect("results serialise"));
            continue;
        }
        let title = q.title.as_deref().unwrap_or("");
        let id = q.id.as_deref().unwrap_or("-");
        println!("line {}: {}  {id}  {title}", q.line, q.status);
        if let Some(e) = &q.error {
            println!("    {e}");
        }
        match q.reason {
            Some("no-source") => println!("    calibre doesn't have this source"),
            Some("no-text") => println!(
                "    the source has no text to search; is it a scan, or not in calibre's full-text index?"
            ),
            Some(_) => println!("    not in its text ({})", q.searched.join(", ")),
            None => {}
        }
        if let Some(c) = &q.closest {
            println!("    the closest is: {c}");
        }
        if q.note == Some("conflict") {
            println!(
                "    not added, as it has a different note: {}",
                q.current_note.as_deref().unwrap_or("")
            );
        }
        for o in &q.overlaps {
            println!("    overlaps with {}: {}", o.id, o.text);
        }
        match &q.place {
            Some(p) if p.matched == "ambiguous" => println!(
                "    in the source {} times; give the words before or after it",
                p.occurrences.unwrap_or(0)
            ),
            Some(p) if p.matched == "unmatched" => println!(
                "    not placed in the book: {}",
                p.reason.as_deref().unwrap_or("unknown")
            ),
            _ => {}
        }
    }
    if !json {
        let count = |s: &str| quotes.iter().filter(|q| q.status == s).count();
        println!(
            "{}{} created, {} already there, {} deleted, {} refused, {} errors",
            if dry_run { "dry run: " } else { "" },
            count("created"),
            count("exists"),
            count("deleted"),
            count("refused"),
            count("error")
        );
    }
    if quotes
        .iter()
        .any(|q| matches!(q.status, "error" | "refused") || q.note == Some("conflict"))
    {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn run_note(
    id: &str,
    change: Option<Change>,
    archive: &Path,
    dry_run: bool,
    json: bool,
) -> ExitCode {
    let text = |t: String| if t == "-" { read_stdin() } else { Ok(t) };
    let change = match change {
        Some(Change::Add(t)) => text(t).map(|t| Some(Change::Add(t))),
        Some(Change::Replace(t)) => text(t).map(|t| Some(Change::Replace(t))),
        Some(Change::Join(t)) => text(t).map(|t| Some(Change::Join(t))),
        other => Ok(other),
    };
    let given = change.clone();
    let r = match change.and_then(|c| note(archive, id, c.as_ref(), dry_run)) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let failed = matches!(r.status, "conflict" | "unknown" | "deleted" | "ambiguous");
    if json {
        println!("{}", serde_json::to_string(&r).expect("notes serialise"));
    } else if let ("conflict", Ok(Some(Change::Add(given)))) = (r.status, given) {
        eprintln!(
            "{id} has a different note already; nothing changed. Use --replace or --join.\n\nIt has:\n{}\n\nYou gave:\n{}",
            r.note.as_deref().unwrap_or(""),
            given.trim()
        );
    } else if failed {
        eprintln!("{id}: {}", r.status);
    } else {
        if r.status != "found" {
            eprintln!("{}{}", r.status, if dry_run { " (dry run)" } else { "" });
        }
        if let Some(n) = &r.note {
            println!("{n}");
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn run_sources(
    ids: &[String],
    (inbox, kinds): (bool, &[String]),
    archive: &Path,
    library: Option<PathBuf>,
    config: Option<&Path>,
    json: bool,
) -> ExitCode {
    let sources = Config::load(config, archive).and_then(|config| {
        let library = library.or(config.calibre.library);
        if library.is_none() {
            eprintln!("{NO_LIBRARY}");
        }
        if let Some(id) = ids.iter().find(|id| !is_source_id(id)) {
            return Err(format!("{id:?} is not a source's ID"));
        }
        let sources = Sources::of(
            &Archive::load(archive)?,
            library.as_deref(),
            config.calibre.kind_column.as_deref(),
        )?;
        Ok(if ids.is_empty() {
            let mut all = sources.all();
            let known: std::collections::BTreeSet<String> =
                all.iter().filter_map(|s| s.kind.clone()).collect();
            let kinds: Vec<String> = kinds.iter().map(|k| k.to_lowercase()).collect();
            if let Some(k) = kinds.iter().find(|k| !known.contains(*k)) {
                let known: Vec<String> = known.into_iter().collect();
                let known = if known.is_empty() {
                    "none has a kind".to_string()
                } else {
                    format!("there are: {}", known.join(", "))
                };
                return Err(format!("no source is of the kind {k:?}; {known}"));
            }
            all.retain(|s| {
                let kind = s.kind.as_ref();
                (!inbox || !s.in_calibre)
                    && (kinds.is_empty() || kind.is_some_and(|k| kinds.contains(k)))
            });
            all
        } else {
            ids.iter().map(|id| sources.lookup(id)).collect()
        })
    });
    let sources = match sources {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    for s in &sources {
        let line = if json {
            serde_json::to_string(s).expect("sources serialise")
        } else if ids.is_empty() {
            s.line()
        } else if let Some(title) = &s.title {
            let by = if s.authors.is_empty() {
                String::new()
            } else {
                format!(" by {}", s.authors.join("; "))
            };
            format!(
                "{title}{by}\n{}{} highlight(s)  {}\n{}\n{}",
                s.kind.as_ref().map_or(String::new(), |k| format!("{k}  ")),
                s.highlights,
                s.formats.join(", "),
                s.open
                    .as_deref()
                    .or(s.web.as_deref())
                    .unwrap_or("Not in calibre"),
                s.link.as_deref().unwrap_or("")
            )
        } else {
            eprintln!("{}: no source has this ID", s.queried);
            continue;
        };
        // A closed pipe (fzf exiting early) just ends the listing.
        if writeln!(out, "{line}").is_err() {
            break;
        }
    }
    if sources.iter().any(|s| s.status == "unknown") {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

const NO_LIBRARY: &str = "warning: no calibre library given; only sources in the archive are known";

/// The day it is now, in the archive's time zone.
fn today(config: &Config) -> Result<jiff::civil::Date, String> {
    let tz = &config.parse_config().timezone;
    let tz = jiff::tz::TimeZone::get(tz).map_err(|e| e.to_string())?;
    Ok(jiff::Timestamp::now().to_zoned(tz).date())
}

fn run_authors(ids: &[String], kinds: &[String], args: &StoreArgs) -> Result<ExitCode, String> {
    let config = Config::load(args.config.as_deref(), &args.archive)?;
    let library = args.library.clone().or(config.calibre.library);
    if library.is_none() {
        eprintln!("{NO_LIBRARY}");
    }
    if let Some(id) = ids.iter().find(|id| !is_source_id(id)) {
        return Err(format!("{id:?} is not an author's ID"));
    }
    let archive = Archive::load(&args.archive)?;
    let sources = Sources::of(&archive, library.as_deref(), None)?.all();
    let mut found = authors(&archive.authors, &sources, ids);
    if !kinds.is_empty() {
        let is = |k: &String| kinds.iter().any(|x| x.eq_ignore_ascii_case(k));
        found.retain(|a| a.kind.as_ref().is_some_and(is));
    }
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    for a in &found {
        let line = if args.json {
            serde_json::to_string(a).expect("authors serialise")
        } else if ids.is_empty() {
            a.line()
        } else if let (Some(name), Some(link)) = (&a.name, &a.link) {
            let mut lines = vec![name.clone()];
            if !a.other_names.is_empty() {
                lines.push(format!("also {}", a.other_names.join("; ")));
            }
            lines.extend(a.sources.iter().map(|s| format!("    {}", s.title)));
            lines.push(link.clone());
            lines.join("\n")
        } else {
            eprintln!("{}: no author has this ID", a.queried);
            continue;
        };
        // A closed pipe (fzf exiting early) just ends the listing.
        if writeln!(out, "{line}").is_err() {
            break;
        }
    }
    let unknown = found.iter().any(|a| a.status == "unknown");
    Ok(if unknown {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

fn run_author(command: AuthorCommand) -> Result<ExitCode, String> {
    let (args, dry_run) = match &command {
        AuthorCommand::Collect { stores, dry_run }
        | AuthorCommand::Add {
            stores, dry_run, ..
        }
        | AuthorCommand::Edit {
            stores, dry_run, ..
        }
        | AuthorCommand::Join {
            stores, dry_run, ..
        }
        | AuthorCommand::Remove {
            stores, dry_run, ..
        } => (stores, *dry_run),
    };
    let config = Config::load(args.config.as_deref(), &args.archive)?;
    let library = args.library.clone().or(config.calibre.library.clone());
    if library.is_none() {
        eprintln!("{NO_LIBRARY}");
    }
    let stores = Stores {
        archive: &args.archive,
        library: library.as_deref(),
        kind_column: None,
        threshold: config.derive_config().book_match.threshold,
    };
    let is_id = |id: &str| {
        let ok = is_source_id(id).then_some(());
        ok.ok_or_else(|| format!("{id:?} is not an author's ID"))
    };
    let changes = match &command {
        AuthorCommand::Collect { .. } => author_change::collect(stores, dry_run)?,
        AuthorCommand::Add { file, .. } => {
            author_change::add(&read_input(file)?, stores, today(&config)?, dry_run)?
        }
        AuthorCommand::Edit { file, .. } => {
            author_change::edit(&read_input(file)?, stores, dry_run)?
        }
        AuthorCommand::Join {
            id: Some(id),
            other,
            ..
        } => {
            let other = other.as_deref().unwrap_or("");
            is_id(id)?;
            is_id(other)?;
            vec![author_change::join(id, other, stores.archive, dry_run)?]
        }
        AuthorCommand::Join { id: None, .. } => {
            let pairs = author_change::suggest(stores)?;
            for p in &pairs {
                if args.json {
                    println!("{}", serde_json::to_string(p).expect("pairs serialise"));
                } else {
                    println!("{}  /  {}", p.name, p.other_name);
                    println!("    flor author join {} {}", p.id, p.other_id);
                }
            }
            if !args.json {
                println!("{} pair(s) that may be one author", pairs.len());
            }
            return Ok(ExitCode::SUCCESS);
        }
        AuthorCommand::Remove { id, notes, .. } => {
            is_id(id)?;
            vec![author_change::remove(id, stores, notes, dry_run)?]
        }
    };
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for c in &changes {
        *counts.entry(c.status).or_default() += 1;
        if args.json {
            println!("{}", serde_json::to_string(c).expect("results serialise"));
            continue;
        }
        let line = c.line.map_or(String::new(), |n| format!("line {n}: "));
        let what = c.link.as_deref().unwrap_or("");
        println!("{line}{}  {what}", c.status);
        if let Some(e) = &c.error {
            println!("    {e}");
        }
        for r in &c.references {
            println!("    {}:{}", r.file, r.line);
        }
    }
    if !args.json {
        let counts: Vec<String> = counts.iter().map(|(s, n)| format!("{n} {s}")).collect();
        let counts = if counts.is_empty() {
            "nothing new".into()
        } else {
            counts.join(", ")
        };
        println!("{}{counts}", if dry_run { "dry run: " } else { "" });
    }
    let wrong =
        |c: &author_change::AuthorChange| matches!(c.status, "error" | "unknown" | "linked");
    Ok(if changes.iter().any(wrong) {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

fn run_source(command: SourceCommand) -> Result<ExitCode, String> {
    let args = match &command {
        SourceCommand::Add { stores, .. }
        | SourceCommand::Edit { stores, .. }
        | SourceCommand::Connect { stores, .. }
        | SourceCommand::Disconnect { stores, .. }
        | SourceCommand::Remove { stores, .. } => stores,
    };
    let config = Config::load(args.config.as_deref(), &args.archive)?;
    let library = args.library.clone().or(config.calibre.library.clone());
    let stores = Stores {
        archive: &args.archive,
        library: library.as_deref(),
        kind_column: config.calibre.kind_column.as_deref(),
        threshold: config.derive_config().book_match.threshold,
    };
    let json = args.json;
    let is_id = |id: &str| {
        let ok = is_source_id(id).then_some(());
        ok.ok_or_else(|| format!("{id:?} is not a source's ID"))
    };
    let print = |line: String| println!("{line}");
    match &command {
        SourceCommand::Add { file, dry_run, .. } | SourceCommand::Edit { file, dry_run, .. } => {
            if library.is_none() {
                eprintln!("{NO_LIBRARY}");
            }
            let input = read_input(file)?;
            let changes = match &command {
                SourceCommand::Add { .. } => {
                    add_sources(&input, stores, today(&config)?, *dry_run)?
                }
                _ => edit(&input, stores, *dry_run)?,
            };
            return Ok(print_source_changes(&changes, *dry_run, json));
        }
        SourceCommand::Connect { id: None, .. } => {
            let all = suggest(stores)?;
            let without = all.iter().filter(|s| s.matches.is_empty()).count();
            for s in &all {
                if json {
                    print(serde_json::to_string(s).expect("suggestions serialise"));
                } else if !s.matches.is_empty() {
                    println!("{}  {}", s.title, s.authors.join("; "));
                    for m in &s.matches {
                        println!("    by {}: {}  {}", m.by, m.title, m.authors.join("; "));
                        println!("        flor source connect {} {}", s.id, m.id);
                    }
                }
            }
            if !json {
                println!(
                    "{} in the inbox, {without} with nothing like them in calibre",
                    all.len()
                );
            }
        }
        SourceCommand::Connect {
            id: Some(id),
            to,
            dry_run,
            ..
        } => {
            let to = to.as_deref().unwrap_or("");
            is_id(id)?;
            is_id(to)?;
            let c = connect(id, to, stores, *dry_run)?;
            if json {
                print(serde_json::to_string(&c).expect("reports serialise"));
            } else {
                let dry = if *dry_run { "dry run: " } else { "" };
                println!("{dry}{}: {}", c.status, c.title);
                if let Some(f) = &c.joined {
                    println!("    what {f} had is now part of it");
                }
            }
        }
        SourceCommand::Disconnect { id, dry_run, .. } => {
            is_id(id)?;
            let c = disconnect(id, stores, *dry_run)?;
            if json {
                print(serde_json::to_string(&c).expect("reports serialise"));
            } else {
                let dry = if *dry_run { "dry run: " } else { "" };
                println!("{dry}{}: {}", c.status, c.title);
            }
        }
        SourceCommand::Remove {
            id, notes, dry_run, ..
        } => {
            is_id(id)?;
            let r = remove(id, stores.archive, notes, *dry_run)?;
            let title = r.title.as_deref().unwrap_or(id);
            if json {
                print(serde_json::to_string(&r).expect("reports serialise"));
            } else if r.status == "linked" {
                eprintln!("{title} stays, as notes link to it:");
                for x in &r.references {
                    eprintln!("    {}:{}", x.file, x.line);
                }
            } else {
                let dry = if *dry_run { "dry run: " } else { "" };
                println!("{dry}{}: {title}", r.status);
            }
            if r.status != "removed" {
                return Ok(ExitCode::FAILURE);
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn print_source_changes(changes: &[SourceChange], dry_run: bool, json: bool) -> ExitCode {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for c in changes {
        *counts.entry(c.status).or_default() += 1;
        if json {
            println!("{}", serde_json::to_string(c).expect("results serialise"));
            continue;
        }
        let what = c.link.as_deref().or(c.title.as_deref()).unwrap_or("");
        println!("line {}: {}  {what}", c.line, c.status);
        if let Some(e) = &c.error {
            println!("    {e}");
        }
        if c.status != "exists" {
            for m in &c.matches {
                let by = m.authors.join("; ");
                println!("    same {}: {}  {}  {by}", m.by, m.id, m.title);
            }
        }
    }
    if !json {
        let counts: Vec<String> = counts.iter().map(|(s, n)| format!("{n} {s}")).collect();
        let dry = if dry_run { "dry run: " } else { "" };
        println!("{dry}{}", counts.join(", "));
    }
    let fine = |c: &SourceChange| matches!(c.status, "added" | "exists" | "changed" | "unchanged");
    if changes.iter().all(fine) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn run_short_title(
    id: &str,
    change: Option<short_title::Change>,
    archive: &Path,
    library: Option<&Path>,
    dry_run: bool,
    json: bool,
) -> Result<ExitCode, String> {
    if !is_source_id(id) {
        return Err(format!("{id:?} is not a source's ID"));
    }
    if library.is_none() {
        eprintln!("{NO_LIBRARY}");
    }
    let r = short_title(archive, library, id, change.as_ref(), dry_run)?;
    let title = r.title.as_deref().unwrap_or("");
    if json {
        println!("{}", serde_json::to_string(&r).expect("reports serialise"));
    } else if r.status == "unknown" {
        eprintln!("{id}: no source has this ID");
    } else if let Some(other) = &r.conflict {
        eprintln!("nothing changed: another source goes by that name: {other}");
    } else {
        if r.status != "found" {
            eprintln!("{}{}", r.status, if dry_run { " (dry run)" } else { "" });
        }
        match &r.short_title {
            Some(s) => println!("{s}\n    {title}"),
            None => println!("{title}\n    no short title"),
        }
    }
    Ok(if matches!(r.status, "conflict" | "unknown") {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

fn run_references(
    (id, of_sources): (&str, bool),
    notes: &Path,
    archive: &Path,
    library: Option<PathBuf>,
    config: Option<&Path>,
    json: bool,
) -> ExitCode {
    let result = Config::load(config, archive).and_then(|config| {
        let library = library.or(config.calibre.library);
        references(id, notes, archive, library.as_deref(), of_sources)
    });
    let r = match result {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    if json {
        println!(
            "{}",
            serde_json::to_string(&r).expect("references serialise")
        );
        return ExitCode::SUCCESS;
    }
    if r.status == "unknown" {
        eprintln!("{id}: not in the archive or calibre; looking for it in the notes anyway");
    }
    for x in &r.references {
        println!("{}:{}", x.file, x.line);
        match x.kind {
            Kind::Source | Kind::Author => println!("    {}", x.text),
            Kind::Highlight => {
                // The line is only an ID and a title, so show what led to it.
                if let Some(before) = &x.before {
                    println!("    {before}");
                }
                println!("    > {}", x.text);
            }
        }
    }
    println!("{} reference(s)", r.count);
    ExitCode::SUCCESS
}

fn print_resolved(r: &Resolved) {
    let alias = if r.via_alias() {
        format!(" (alias {})", r.queried)
    } else {
        String::new()
    };
    println!("{}{alias}", r.canonical_id());
    let authors = if r.book.authors.is_empty() {
        String::new()
    } else {
        format!(" by {}", r.book.authors.join("; "))
    };
    println!("{}{authors}  [{}]", r.book.title, r.file_name);
    if let Some(short) = &r.book.short_title {
        println!("cited as {short}");
    }
    let e = &r.entry;
    let place = e.kindle.as_ref().and_then(|k| {
        k.location
            .map(|[a, b]| format!("loc {a}-{b}"))
            .or(k.page.map(|[a, b]| format!("p {a}-{b}")))
    });
    println!(
        "{}  {}",
        place.unwrap_or_default(),
        e.created.as_deref().unwrap_or("no date")
    );
    let chapter = florilegium::list::chapter(e);
    if !chapter.is_empty() {
        println!("Chapter: {chapter}");
    }
    if let Some(t) = &e.text {
        println!("\n{t}");
    }
    if let Some(n) = &e.note {
        println!("\nNote: {n}");
    }
}

fn run_ingest(clippings: &Path, archive: &Path, config: Option<&Path>, dry_run: bool) -> ExitCode {
    let result = Config::load(config, archive).and_then(|config| {
        let input = std::fs::read_to_string(clippings)
            .map_err(|e| format!("cannot read {}: {e}", clippings.display()))?;
        ingest_clippings(&input, archive, &config, dry_run)
    });
    match result {
        Ok(report) => {
            print_ingest(&report, dry_run);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn print_ingest(r: &IngestReport, dry_run: bool) {
    print_book_reports(&r.books, &r.saved, dry_run);
    for (title, file) in &r.joined_sources {
        println!("\n{title:?} is the source you added as {file}; its highlights are there.");
    }
    let p = &r.parsed;
    let warnings =
        p.warnings.len() + r.orphan_notes.len() + r.joined_notes.len() + r.warnings.len();
    if warnings > 0 {
        println!("\nWarnings ({warnings}):");
        for w in &p.warnings {
            println!("  clippings line {}: {}", w.line, w.message);
        }
        for (title, line, text) in &r.orphan_notes {
            let text: String = text.chars().take(60).collect();
            println!("  clippings line {line}: orphan note {text:?} in {title}");
        }
        for (title, line) in &r.joined_notes {
            println!("  clippings line {line}: several notes joined on one highlight in {title}");
        }
        for w in &r.warnings {
            println!("  {w}");
        }
    }
    println!(
        "\n(skipped {} bookmarks, {} clipping-limit stubs)",
        p.bookmarks, p.stubs
    );
}

fn inspect_clippings(
    path: &Path,
    book: Option<&str>,
    archive: Option<&Path>,
    config: Option<&Path>,
) -> ExitCode {
    // Without an archive only an explicit settings file applies.
    let loaded = match (config, archive) {
        (None, None) => Ok(Config::default()),
        _ => Config::load(config, archive.unwrap_or(Path::new(""))),
    };
    let config = match loaded {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let input = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("cannot read {}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    };
    let parsed = match parse(&input, &config.parse_config()) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };

    let notes = parsed
        .clippings
        .iter()
        .filter(|c| c.kind == EntryKind::Note)
        .count();
    println!(
        "{}: {} clippings ({} highlights, {} notes), {} bookmarks, {} stubs, {} warnings",
        path.display(),
        parsed.clippings.len(),
        parsed.clippings.len() - notes,
        notes,
        parsed.bookmarks,
        parsed.stubs,
        parsed.warnings.len(),
    );

    let mut raw: BTreeMap<String, Vec<&RawClipping>> = BTreeMap::new();
    for c in &parsed.clippings {
        raw.entry(key_v1(&c.title_line)).or_default().push(c);
    }
    let books = replay(&parsed.clippings, &config.replay_config());

    let highlights = parsed.clippings.len() - notes;
    let entries = books
        .iter()
        .flat_map(|b| &b.clusters)
        .filter(|c| c.kind == EntryKind::Highlight)
        .count();
    let attached = books
        .iter()
        .flat_map(|b| &b.clusters)
        .filter(|c| c.note.is_some())
        .count();
    let orphans: Vec<_> = books
        .iter()
        .flat_map(|b| b.clusters.iter().map(move |c| (b, c)))
        .filter(|(_, c)| c.kind == EntryKind::Note)
        .collect();
    println!(
        "replay: {highlights} highlights fold into {entries} entries; {attached} notes attached, {} orphan notes",
        orphans.len()
    );

    println!(
        "\nBooks ({}):\n  {:>5} {:>5} {:>7} {:>7}  {:10}  {:10}  TITLE",
        books.len(),
        "HL",
        "NOTES",
        "ENTRIES",
        "ORPHANS",
        "FIRST",
        "LAST"
    );
    for b in &books {
        let clips = &raw[&b.key];
        let notes = clips.iter().filter(|c| c.kind == EntryKind::Note).count();
        let orphans = b
            .clusters
            .iter()
            .filter(|c| c.kind == EntryKind::Note)
            .count();
        let dates: Vec<String> = clips
            .iter()
            .filter_map(|c| c.created)
            .map(|t| t.to_string()[..10].to_string())
            .collect();
        println!(
            "  {:>5} {:>5} {:>7} {:>7}  {:10}  {:10}  {}",
            clips.len() - notes,
            notes,
            b.clusters.len() - orphans,
            orphans,
            dates.iter().min().map_or("-", String::as_str),
            dates.iter().max().map_or("-", String::as_str),
            b.title_lines[0],
        );
    }

    if let Some(needle) = book {
        let needle = needle.to_lowercase();
        for b in books.iter().filter(|b| b.key.contains(&needle)) {
            println!("\n{}", b.title_lines.join(" | "));
            for c in &b.clusters {
                let members: Vec<String> = c.members.iter().map(|i| format!("#{i}")).collect();
                println!(
                    "  {} {:24} {}",
                    c.id,
                    members.join("+"),
                    describe(&c.latest)
                );
                if let Some(note) = &c.note {
                    let note: String = note.replace('\n', " / ").chars().take(90).collect();
                    println!("  {:47} note: {note}", "");
                }
            }
        }
    }

    if !orphans.is_empty() {
        println!("\nOrphan notes (no highlight contains their location):");
        for (b, c) in &orphans {
            let text: String = c
                .latest
                .text
                .replace('\n', " / ")
                .chars()
                .take(70)
                .collect();
            println!("  line {}: {} | {}", c.latest.line, text, b.title_lines[0]);
        }
    }

    if !parsed.warnings.is_empty() {
        println!("\nWarnings:");
        for w in &parsed.warnings {
            println!("  line {}: {}", w.line, w.message);
        }
    }
    ExitCode::SUCCESS
}

fn describe(c: &RawClipping) -> String {
    let range = |(a, b): (u32, u32)| {
        if a == b {
            a.to_string()
        } else {
            format!("{a}-{b}")
        }
    };
    let pos = [
        c.location.map(|l| format!("loc {}", range(l))),
        c.page.map(|p| format!("p {}", range(p))),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" ");
    let date = c.created.map_or("no date".to_string(), |t| {
        t.to_string()[..16].replace('T', " ")
    });
    let kind = if c.kind == EntryKind::Note {
        "NOTE "
    } else {
        ""
    };
    let text: String = c.text.replace('\n', " / ").chars().take(90).collect();
    format!("{:22} {}  {kind}{text}", pos, date)
}

fn print_book_reports(
    books: &[BookReport],
    saved: &florilegium::archive::SaveReport,
    dry_run: bool,
) {
    let sum = |f: fn(&BookReport) -> usize| books.iter().map(f).sum::<usize>();
    let merges: Vec<_> = books
        .iter()
        .flat_map(|b| b.merges.iter().map(move |m| (b, m)))
        .collect();
    println!(
        "{} books: {} entries created, {} updated, {} unchanged, {} merged, {} matched tombstones",
        books.len(),
        sum(|b| b.created),
        sum(|b| b.updated),
        sum(|b| b.unchanged),
        merges.len(),
        sum(|b| b.tombstone_matched),
    );
    let verb = if dry_run { "would write" } else { "wrote" };
    println!(
        "files: {verb} {} new, {} changed; {} unchanged",
        saved.created.len(),
        saved.updated.len(),
        saved.unchanged
    );

    let changed: Vec<_> = books.iter().filter(|b| b.changed()).collect();
    if !changed.is_empty() {
        println!("\nChanged books:");
        for b in changed {
            let new = if b.new_file { " (new file)" } else { "" };
            println!(
                "  +{} ~{} ={} merged {} tombstone {}  {}{new}",
                b.created,
                b.updated,
                b.unchanged,
                b.merges.len(),
                b.tombstone_matched,
                b.file_name
            );
        }
    }
    if !merges.is_empty() {
        println!("\n!! Entries merged because an incoming entry joined them (review these):");
        for (b, (id, absorbed)) in merges {
            println!("  {id} absorbed {} in {}", absorbed.join(", "), b.file_name);
        }
    }
}
