use callbox::daemon::protocol::{self, DaemonStatus, Request, Verb};
use callbox::daemon::{self, Forced};
use callbox::logging::{self, noted};
use callbox::part::{self, Part};
use callbox::{hear, out, service, status};
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use say::config::Config;
use say::language::Language;
use say::mcp::{self, Probe};
use say::mute::Ending;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tokio_util::sync::CancellationToken;
use tracing::info;

#[derive(Parser)]
#[command(name = "callbox", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

/// `Cli::parse()`, with "callbox" and the tagline above the help: "callbox"
/// in colour only when stdout is a real terminal and `NO_COLOR` is unset.
fn cli() -> Cli {
    let coloured = std::io::stdout().is_terminal() && !callbox::tui::logo::no_color();
    let matches = Cli::command()
        .before_help(callbox::tui::logo::banner(coloured))
        .help_template("{before-help}{usage-heading} {usage}\n\n{all-args}{after-help}")
        .get_matches();
    Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit())
}

#[derive(Subcommand)]
enum Command {
    /// Run callbox in the background, now and at every login.
    Start,
    /// Stop callbox, and no longer start it at login.
    Stop,
    /// Turn dictation on or off, now and at every login. On starts callbox
    /// too if it isn't running.
    Dictation {
        #[arg(value_enum, value_name = "on|off")]
        switch: Switch,
    },
    /// Turn live mode on or off, or flip it: the microphone stays open and
    /// each turn you say is typed and sent with Return, until you leave it.
    Live {
        #[arg(value_enum, value_name = "on|off")]
        switch: Option<Switch>,
    },
    /// Show callbox and each part: speech's agents and dictation's key.
    Status {
        /// Print the daemon's status and speech's raw `/health` response as
        /// JSON instead of a summary.
        #[arg(long)]
        json: bool,
    },
    /// Show what callbox is doing now: dictating, or which agent speaks.
    Now {
        /// Print it as one line of JSON, numbering the change it is at.
        #[arg(long)]
        json: bool,
        /// Wait until it has changed since change N, as --json numbers
        /// them, or for 5 minutes at most.
        #[arg(long, value_name = "N")]
        after: Option<u64>,
    },
    /// Change settings on a screen, or one at a time with get and set.
    Config {
        #[command(subcommand)]
        action: Option<ConfigAction>,
    },
    /// Speak text, to audition a voice.
    Say {
        /// A voice id (browse them in `callbox config`), over the configured
        /// one.
        #[arg(long, value_name = "ID")]
        voice: Option<String>,
        /// The language the words are in, by its code, as `say` takes
        /// it; English when missing or not one callbox speaks.
        #[arg(long, value_name = "CODE")]
        language: Option<String>,
        /// What to say.
        #[arg(required = true)]
        text: Vec<String>,
    },
    /// Make a voice of your own from a recording.
    Clone {
        /// Its id: lower-case letters, digits and hyphens, a letter first.
        name: String,
        /// The recording, a WAV file of any rate and channels: up to its
        /// first 10 s of you speaking, 5 s at least. Without it, callbox
        /// records you reading a passage for 10 s.
        #[arg(long, value_name = "WAV")]
        from: Option<PathBuf>,
    },
    /// Stop what is being said, and drop what is queued.
    Hush,
    /// Silence agents, for a while, until a time, or until unmuted.
    Mute {
        /// How long, such as 30m or 1h30m, or until when, such as 7:00,
        /// 23:30 or 7am: the next time the clock reads it.
        #[arg(value_name = "WHEN", value_parser = say::mute::parse)]
        ending: Option<Ending>,
    },
    /// Let agents speak again.
    Unmute,
    /// List the last dictations, newest first; or copy one, or forget
    /// them all.
    #[command(args_conflicts_with_subcommands = true)]
    History {
        #[command(subcommand)]
        action: Option<HistoryAction>,
        /// Print them as JSON, numbered as `callbox history copy` takes
        /// them.
        #[arg(long)]
        json: bool,
    },
    /// Hear you once, or a WAV file, and print the words.
    Transcribe {
        /// A WAV file to hear instead of you; callbox needn't be running.
        wav: Option<PathBuf>,
        /// With a file: print how fast it was heard, the model's load and
        /// warm-up, and how soon after its end the last words came.
        #[arg(long, requires = "wav")]
        timings: bool,
        /// With a file: milliseconds of audio per push, as a microphone
        /// would deliver it.
        #[arg(long, default_value_t = 80, value_name = "MS", requires = "wav")]
        chunk_ms: u32,
    },
    /// Install or remove the Herdr mod, which shows which agent speaks.
    Herdr {
        #[command(subcommand)]
        action: HerdrAction,
    },
    /// Press, release, toggle or cancel dictation's key, for a key bound
    /// in a compositor, which docs/linux.md binds.
    #[command(hide = true)]
    Key {
        #[arg(value_enum)]
        verb: Verb,
    },
    /// Show each part's models, present or missing; --fetch gets what is
    /// missing, as callbox does by itself, for the tests and scripts.
    #[command(hide = true)]
    Models {
        /// One part's models; both parts' when none is named.
        part: Option<Part>,
        /// Download what is missing.
        #[arg(long)]
        fetch: bool,
    },
    /// Run callbox in the foreground, with speech, and dictation if it is
    /// on; or one part alone, for a developer run.
    Run {
        #[command(subcommand)]
        part: Option<RunPart>,
        /// Log to the daily files even with a terminal on stdout. The
        /// supervisor Windows starts the daemon from asks for it: its
        /// console is hidden, and still counts as one.
        #[arg(long, hide = true, global = true)]
        log_files: bool,
    },
    /// Run the daemon, and again whenever it ends any way but cleanly:
    /// what the task that starts callbox at logon runs, since Task
    /// Scheduler will not do it. The Mac has launchd for this.
    #[cfg(windows)]
    #[command(hide = true)]
    Supervise,
    /// Print the prompt speech gives agents, for clients that drop it.
    #[command(hide = true)]
    Prompt,
    /// Exit 0 when Accessibility is granted, 1 when not: what the daemon
    /// runs while dictation waits for it, since macOS answers a process as
    /// it did when that process started.
    #[command(hide = true)]
    Trusted,
}

/// Whether `callbox dictation` turns it on or off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
#[value(rename_all = "lower")]
enum Switch {
    On,
    Off,
}

/// What `callbox history` does besides listing the dictations.
#[derive(Subcommand)]
enum HistoryAction {
    /// Copy a dictation to the clipboard: the last, or the one with this
    /// number.
    Copy {
        #[arg(default_value_t = 1)]
        number: usize,
    },
    /// Forget them all.
    Clear,
}

/// What `callbox herdr` does with the mod built into callbox.
#[derive(Subcommand)]
enum HerdrAction {
    /// Install the mod in Herdr, or update it to this callbox's.
    Install,
    /// Remove the mod from Herdr.
    Uninstall,
}

/// What `callbox config` does without its screen, for scripts and the menu
/// bar app.
#[derive(Subcommand)]
enum ConfigAction {
    /// Print a setting's value, or every one's as TOML.
    Get {
        /// The setting: speech.voice, speech.volume, speech.quiet_hours,
        /// speech.character,
        /// dictation.key, dictation.language (off a Mac),
        /// dictation.sounds, dictation.background.volume,
        /// dictation.history, dictation.builtin_vocabulary (on a Mac),
        /// dictation.learn_vocabulary (on a Mac) or dictation.apps (on a
        /// Mac).
        key: Option<String>,
        /// Print JSON instead, with each setting's help and choices.
        #[arg(long)]
        json: bool,
    },
    /// Change a setting, refusing a value it cannot take.
    Set {
        /// The setting, as get takes it.
        key: String,
        /// Its new value; "" puts the default character back, off ends
        /// the quiet hours, which 22:00-07:00 sets. "Herdr, Zed" keeps
        /// dictation to those apps; "" lets it into any.
        #[arg(allow_hyphen_values = true)]
        value: String,
    },
}

/// The part `callbox run` runs alone, with its own options. Whether
/// dictation is on is left as it was.
#[derive(Subcommand)]
enum RunPart {
    /// speech alone, the MCP server agents speak through.
    Speech {
        /// Serve only the MCP server, for evals: no models or audio, and
        /// `say` plays nothing.
        #[arg(long, hide = true)]
        serve_only: bool,
        /// With `--serve-only`, append each `say` to this file as a line
        /// of JSON, for the evals to read.
        #[arg(long, hide = true, requires = "serve_only", value_name = "FILE")]
        speak_log: Option<PathBuf>,
    },
    /// dictation alone, the key that types what you say.
    Dictation {
        /// Hear this WAV file, from its start, at each dictation.
        #[arg(long, value_name = "WAV")]
        input: Option<PathBuf>,
        /// Append what would be typed to this file instead of typing it.
        #[arg(long, value_name = "FILE")]
        output: Option<PathBuf>,
        /// Don't watch the key; only `callbox key press` and the like
        /// start a dictation.
        #[arg(long)]
        no_keys: bool,
    },
}

/// Cancels `shutdown` when `signal`, a Ctrl+C, comes. An error is the
/// handler failing to register, as it may for a daemon with no console:
/// then no Ctrl+C will come, and `callbox stop` is what shuts it down.
async fn cancel_on(signal: impl Future<Output = std::io::Result<()>>, shutdown: CancellationToken) {
    match signal.await {
        Ok(()) => shutdown.cancel(),
        Err(e) => tracing::warn!("Ctrl+C will not stop speech: {e}"),
    }
}

/// The MCP server alone, as the daemon serves it once speech is on, for
/// evals: the instructions for the configured voice and `say` with its
/// usual replies, but no models, audio output or stats, so nothing is
/// heard.
/// `speak_log` names a file to append each `say` to, as a line of JSON.
async fn serve_only(config: Config, speak_log: Option<PathBuf>) -> anyhow::Result<()> {
    use say::engine::{NullOutput, ToneTts};

    if mcp::probe(config.port).await != Probe::Free {
        anyhow::bail!("port {} is in use", config.port);
    }
    let listener = mcp::bind(config.port).await?;
    let shutdown = CancellationToken::new();
    tokio::spawn(cancel_on(tokio::signal::ctrl_c(), shutdown.clone()));
    let mut speech = say::speech::Speech::new(
        Arc::new(ToneTts),
        Arc::new(NullOutput::new()),
        config.speak_max_chars,
        config.voice,
    );
    if let Some(path) = speak_log {
        speech = speech.logging(say::speech::Transcript::open(&path)?);
    }
    let router = mcp::router(
        Arc::new(speech),
        say::agents::AgentHosts::default(),
        Arc::new(say::project::Projects::live(&config)),
        &config,
        mcp::Startup::started(),
        common::Feeds::default(),
        shutdown.clone(),
    );
    info!("speech serving only at {}/mcp", config.base_url());
    mcp::serve(listener, router, shutdown).await
}

fn progress_printer() -> impl FnMut(&str, u64, Option<u64>) {
    let mut last = String::new();
    move |name, done, total| {
        let line = match total {
            Some(t) => format!("{name}: {} / {} MB", done >> 20, t >> 20),
            None => format!("{name}: {} MB", done >> 20),
        };
        if line != last {
            eprintln!("{line}");
            last = line;
        }
    }
}

/// The daemon and each part, as `status::summary` reads them; with
/// `json`, the daemon's status and speech's raw `/health` response, null for
/// either that does not answer, and the last mutes asked for, which the
/// menu bar's Mute lists.
async fn status(config: &Config, json: bool) -> anyhow::Result<()> {
    let say = mcp::probe(config.port).await;
    let daemon = protocol::status(&common::paths::socket());
    if json {
        /// What `--json` prints.
        #[derive(serde::Serialize)]
        struct Both<'a> {
            daemon: Option<&'a DaemonStatus>,
            speech: Option<&'a serde_json::Value>,
            recent_mutes: Vec<RecentMute>,
        }
        /// A mute asked for, as `callbox mute` takes it and as the menu
        /// says it.
        #[derive(serde::Serialize)]
        struct RecentMute {
            when: String,
            title: String,
        }
        let say = match &say {
            Probe::Running(health) => Some(health),
            Probe::Free | Probe::Foreign => None,
        };
        let daemon = daemon.as_ref();
        let recent_mutes = say::mute::recent(&say::mute::recent_file())
            .into_iter()
            .map(|ending| RecentMute {
                when: ending.to_string(),
                title: ending.title(),
            })
            .collect();
        let both = Both {
            daemon,
            speech: say,
            recent_mutes,
        };
        out!("{}", serde_json::to_string_pretty(&both)?);
        return Ok(());
    }
    out!("{}", status::summary(daemon.as_ref(), &say));
    Ok(())
}

/// Cuts off what the running daemon is saying and drops what it has
/// queued. Quiet: it is for a key to run.
async fn hush(config: &Config) -> anyhow::Result<()> {
    post(config, "/hush")
        .await?
        .send()
        .await?
        .error_for_status()?;
    Ok(())
}

/// Mutes agent speech on the running daemon: cuts off speech in progress
/// and silences `say` for a span, until the clock next reads a time, or
/// until `callbox unmute`, through callbox restarting meanwhile. A timed one
/// is remembered among the last 5, for the menu bar.
async fn mute(config: &Config, ending: Option<Ending>) -> anyhow::Result<()> {
    let path = match ending {
        None => "/mute".to_string(),
        Some(Ending::After(span)) => format!("/mute?seconds={}", span.as_secs()),
        Some(Ending::At(time)) => {
            let end = say::mute::next(time).duration_since(UNIX_EPOCH)?;
            format!("/mute?until={}", end.as_secs())
        }
    };
    post(config, &path)
        .await?
        .send()
        .await?
        .error_for_status()?;
    if let Some(ending) = ending {
        say::mute::remember(&say::mute::recent_file(), ending);
    }
    match ending {
        None => out!("Agents are muted until `callbox unmute`."),
        Some(Ending::After(span)) => out!("Agents are muted for {}.", say::mute::words(span)),
        Some(Ending::At(time)) => out!("Agents are muted until {time}."),
    }
    Ok(())
}

/// Unmutes agent speech on the running daemon.
async fn unmute(config: &Config) -> anyhow::Result<()> {
    post(config, "/unmute")
        .await?
        .send()
        .await?
        .error_for_status()?;
    out!("Agents are unmuted.");
    Ok(())
}

/// The `/say` request for `text` and the options given with it.
fn say_body(text: &[String], voice: Option<String>, language: Option<String>) -> serde_json::Value {
    serde_json::json!({
        "text": text.join(" "),
        "voice": voice,
        "language": language,
    })
}

/// Queues `text` behind any agent speech. Quiet unless it is refused.
async fn say(
    config: &Config,
    text: &[String],
    voice: Option<String>,
    language: Option<String>,
) -> anyhow::Result<()> {
    if let Err(e) = say::config::Overrides::new(voice.as_deref(), None) {
        anyhow::bail!("{}", refused(&e));
    }
    let response = post(config, "/say")
        .await?
        .json(&say_body(text, voice, language))
        .send()
        .await?;
    if !response.status().is_success() {
        anyhow::bail!("{}", refused(response.text().await?.trim_end()));
    }
    Ok(())
}

/// `message`, a refusal of `--voice`, named for the flag it came from: say
/// words it for a setting in the file (`voice: …`), and on the command
/// line it was a flag.
fn refused(message: &str) -> String {
    match message.strip_prefix("voice: ") {
        Some(rest) => format!("--voice {rest}"),
        None => message.to_string(),
    }
}

/// A POST to `path` on the running daemon; an error, as `running` says
/// it, when there is none to take it.
async fn post(config: &Config, path: &str) -> anyhow::Result<reqwest::RequestBuilder> {
    running(config).await?;
    Ok(mcp::client(None).post(format!("{}{path}", config.base_url())))
}

/// An error saying callbox is not running, and how to start it, when
/// speech does not answer; or what it is doing while it starts. Behind
/// `callbox: `, as `callbox status` words it.
async fn running(config: &Config) -> anyhow::Result<()> {
    let Probe::Running(health) = mcp::probe(config.port).await else {
        anyhow::bail!("not running; `callbox start` starts it");
    };
    if let Some(doing) = mcp::starting(&health) {
        anyhow::bail!("still starting: {doing}");
    }
    Ok(())
}

/// Each chosen part's models, present or missing, after fetching what is
/// missing when asked to.
async fn models(config: &Config, part: Option<Part>, fetch: bool) -> anyhow::Result<()> {
    for part in part::chosen(part) {
        match part {
            Part::Speech => say_models(config, fetch).await?,
            Part::Dictation => listen_models(fetch)?,
        }
    }
    Ok(())
}

/// speech's models, each by name and path, or missing and how it arrives:
/// what speech starts with, English's pack and the voice, fetched with
/// `fetch`; another language's pack the first time it is spoken.
async fn say_models(config: &Config, fetch: bool) -> anyhow::Result<()> {
    let first = say::models::required(Language::English, config.voice.id)?;
    if fetch {
        say::models::ensure(&first, &mut progress_printer()).await?;
    }
    let dir = say::models::cache_dir()?;
    let rows = say::models::listed(config.voice, &dir);
    let width = rows.iter().map(|(name, ..)| name.len()).max().unwrap_or(0);
    for (name, path, present) in rows {
        if present {
            out!("{name:<width$} {}", path.display());
        } else if first.iter().any(|file| file.name == name) {
            out!("{name:<width$} missing: run `callbox models speech --fetch`");
        } else {
            out!("{name:<width$} missing: fetched the first time it is spoken");
        }
    }
    Ok(())
}

/// The model that hears the language set, on a Mac every language: where
/// it is and whether it is whole; with `fetch`, fetched first.
fn listen_models(fetch: bool) -> anyhow::Result<()> {
    let dir = common::paths::cache_dir();
    let (config, _) = listen::config::Config::load(&common::paths::config_file());
    if fetch {
        listen::models::fetch(&dir, &config)?;
    }
    out!("models in {}", dir.display());
    for (name, whole) in listen::tui::status::models(&config) {
        out!(
            "  {name}  {}",
            if whole {
                "present"
            } else {
                "missing: run `callbox models dictation --fetch`"
            }
        );
    }
    Ok(())
}

/// Forgets the dictations kept.
fn clear_history() -> anyhow::Result<()> {
    listen::history::clear(&common::paths::history_file())?;
    out!("the dictations kept are forgotten");
    Ok(())
}

/// The dictations kept, newest first, as JSON with `json`.
fn history(json: bool) -> anyhow::Result<()> {
    let path = common::paths::history_file();
    let entries = listen::history::load(&path);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    if json {
        out!("{}", dictations(&entries, now)?);
        return Ok(());
    }
    if entries.is_empty() {
        let (config, _) = listen::config::Config::load(&common::paths::config_file());
        if config.history {
            out!("no dictations yet");
        } else {
            out!("history is off; turn it on in `callbox config`");
        }
        return Ok(());
    }
    for (i, entry) in entries.iter().enumerate() {
        out!(
            "{:>2}  {:<11} {}",
            i + 1,
            listen::history::ago(entry.at, now),
            entry.text
        );
    }
    Ok(())
}

/// `entries` as `callbox history --json` prints them, on one line: each
/// numbered as `callbox history copy` takes it, with its time, how long before
/// `now` that was, and its text.
fn dictations(entries: &[listen::history::Entry], now: u64) -> serde_json::Result<String> {
    #[derive(serde::Serialize)]
    struct Dictation<'a> {
        number: usize,
        at: u64,
        ago: String,
        text: &'a str,
    }
    let all: Vec<_> = entries
        .iter()
        .enumerate()
        .map(|(i, entry)| Dictation {
            number: i + 1,
            at: entry.at,
            ago: listen::history::ago(entry.at, now),
            text: &entry.text,
        })
        .collect();
    serde_json::to_string(&all)
}

/// Dictation `number` in `callbox history`, to the clipboard.
fn copy(number: usize) -> anyhow::Result<()> {
    use anyhow::Context;
    let entries = listen::history::load(&common::paths::history_file());
    let entry = number
        .checked_sub(1)
        .and_then(|i| entries.get(i))
        .with_context(|| format!("there is no dictation {number}; see `callbox history`"))?;
    listen::history::copy(&entry.text)?;
    out!("copied dictation {number}");
    Ok(())
}

/// `verb` to dictation's key in the running daemon; quiet unless refused.
/// What callbox is doing, in words, or with `json` as one line of JSON;
/// with `after`, once it has changed since change `after`, or `WAIT` has
/// passed.
fn now(json: bool, after: Option<u64>) -> anyhow::Result<()> {
    let reply = protocol::ask(&common::paths::socket(), &Request::Now(after))?;
    anyhow::ensure!(
        !reply.is_empty(),
        "callbox closed the connection without answering"
    );
    let now: protocol::Now = serde_json::from_str(&protocol::outcome(&reply)?)?;
    if json {
        out!("{}", serde_json::to_string(&now)?);
    } else {
        out!("{}", now.words());
    }
    Ok(())
}

/// Live mode as `switch` says, or flipped: prints which it now is.
fn live(switch: Option<Switch>) -> anyhow::Result<()> {
    let on = switch.map(|switch| switch == Switch::On);
    let reply = protocol::ask(&common::paths::socket(), &Request::Live(on))?;
    out!("live mode {}", protocol::outcome(&reply)?);
    Ok(())
}

fn key(verb: Verb) -> anyhow::Result<()> {
    let reply = protocol::ask(&common::paths::socket(), &Request::Key(verb))?;
    protocol::outcome(&reply)?;
    Ok(())
}

/// Hears `wav` through dictation's recogniser for the language set, as the
/// daemon would, printing the text, then with `timings` the timings to
/// stderr.
fn transcribe(wav: &Path, timings: bool, chunk_ms: u32) -> anyhow::Result<()> {
    use listen::engine::{self, SAMPLE_RATE};
    let (config, _) = listen::config::Config::load(&common::paths::config_file());
    let samples = engine::read_wav(wav)?;
    let seconds = samples.len() as f32 / SAMPLE_RATE as f32;

    let loading = Instant::now();
    let engine = engine::load(config.language, &common::paths::cache_dir(), false)?;
    // Long pauses cut short, as a dictation hears them.
    let mut engine: Box<dyn engine::Recognizer> = Box::new(listen::pauses::Pauses::new(engine));
    let loaded = loading.elapsed();
    // Warm up, as the daemon does.
    let warming = Instant::now();
    engine::transcribe(engine.as_mut(), &vec![0.0; SAMPLE_RATE as usize], 1600)?;
    let warmed = warming.elapsed();

    let chunk = (SAMPLE_RATE * chunk_ms / 1000).max(1) as usize;
    engine.reset();
    let hearing = Instant::now();
    let mut text = String::new();
    for piece in samples.chunks(chunk) {
        text.push_str(&engine.push(piece)?);
    }
    let finishing = Instant::now();
    text.push_str(&engine.finish()?);
    let finished = finishing.elapsed();
    let total = hearing.elapsed();

    out!("{}", text.trim());
    if !timings {
        return Ok(());
    }
    eprintln!(
        "{}: {:.1} s of audio heard in {:.2} s ({:.0}x real time); load {:.2} s, warm-up {:.2} s, last words {:.0} ms after the audio ended",
        engine.name(),
        seconds,
        total.as_secs_f32(),
        seconds / total.as_secs_f32().max(1e-6),
        loaded.as_secs_f32(),
        warmed.as_secs_f32(),
        finished.as_secs_f32() * 1000.0,
    );
    Ok(())
}

/// Whether `command` is the daemon, as launchd or Task Scheduler runs
/// it, and if so whether it was told `--log-files`: `callbox run`, with a
/// part or none, but never `--serve-only`.
fn daemon(command: &Command) -> Option<bool> {
    match command {
        Command::Run {
            part: Some(RunPart::Speech {
                serve_only: true, ..
            }),
            ..
        } => None,
        Command::Run { log_files, .. } => Some(*log_files),
        _ => None,
    }
}

/// Whether `command` is a daemon the service manager runs.
#[cfg(test)]
fn is_daemon(command: &Command) -> bool {
    daemon(command).is_some()
}

/// Whether `command` writes the daily log files: the daemon, when stdout
/// is no terminal or it was told to; on Windows also its supervisor,
/// which says what became of the daemon in the daemon's log.
fn log_files(command: &Command) -> bool {
    #[cfg(windows)]
    if matches!(command, Command::Supervise) {
        return true;
    }
    daemon(command)
        .is_some_and(|told| logging::to_files(true, told, std::io::stdout().is_terminal()))
}

fn main() {
    let cli = cli();
    let files = log_files(&cli.command);
    // Held to the end, so that what was logged last is written.
    let (log, _flush) = match logging::open(files) {
        Ok(log) => log,
        Err(e) => fail(&e),
    };
    tracing_subscriber::fmt()
        .with_env_filter(logging::filter(std::env::var("RUST_LOG").ok().as_deref()))
        .with_ansi(!files)
        .with_writer(log)
        .init();
    if let Err(e) = dispatch(cli.command) {
        fail(&e);
    }
}

/// Prints `error` as `callbox: <error>` to stderr and exits with status 1.
fn fail(error: &anyhow::Error) -> ! {
    eprintln!("callbox: {error:#}");
    std::process::exit(1)
}

fn dispatch(command: Command) -> anyhow::Result<()> {
    // speech's commands talk to it over HTTP; the rest to the daemon over
    // its socket, with no runtime needed.
    let runtime = tokio::runtime::Runtime::new()?;
    match command {
        Command::Run {
            part:
                Some(RunPart::Speech {
                    serve_only: true,
                    speak_log,
                }),
            ..
        } => runtime.block_on(serve_only(Config::load(), speak_log)),
        Command::Run { part, log_files } => {
            let forced = part.map(|part| match part {
                RunPart::Speech { .. } => Forced::Say,
                RunPart::Dictation {
                    input,
                    output,
                    no_keys,
                } => Forced::Listen(listen::part::Options {
                    input,
                    output,
                    no_keys,
                }),
            });
            let granter = listen::grants::system();
            // A developer run of dictation that hears a file records it too.
            let capturer: Box<dyn listen::audio::Capturer> = match &forced {
                Some(Forced::Listen(listen::part::Options {
                    input: Some(wav), ..
                })) => Box::new(listen::audio::File::open(wav.clone())?),
                _ => Box::new(listen::audio::Mic::default()),
            };
            let ended = runtime.block_on(daemon::run(daemon::Options {
                forced,
                granter,
                managed: log_files,
                capturer,
            }));
            // Not waiting on a model still loading or downloading: it is
            // for nothing now.
            runtime.shutdown_background();
            noted(ended, log_files)
        }
        Command::Start => runtime.block_on(service::start()),
        Command::Stop => runtime.block_on(service::stop()),
        Command::Dictation { switch: Switch::On } => runtime.block_on(service::listen_on()),
        Command::Dictation {
            switch: Switch::Off,
        } => service::listen_off(),
        Command::Live { switch } => live(switch),
        #[cfg(windows)]
        Command::Supervise => noted(service::supervise(), true),
        Command::Status { json } => runtime.block_on(status(&Config::load(), json)),
        Command::Now { json, after } => now(json, after),
        Command::Hush => runtime.block_on(hush(&Config::load())),
        Command::Mute { ending } => runtime.block_on(mute(&Config::load(), ending)),
        Command::Unmute => runtime.block_on(unmute(&Config::load())),
        Command::Say {
            text,
            voice,
            language,
        } => runtime.block_on(say(&Config::load(), &text, voice, language)),
        Command::Clone { name, from } => {
            callbox::clone::run(&name, from.as_deref(), &common::paths::socket())
        }
        Command::History { action: None, json } => history(json),
        Command::History {
            action: Some(HistoryAction::Copy { number }),
            ..
        } => copy(number),
        Command::History {
            action: Some(HistoryAction::Clear),
            ..
        } => clear_history(),
        Command::Key { verb } => key(verb),
        Command::Transcribe { wav: None, .. } => {
            let heard = runtime.block_on(hear::listen_once(&common::paths::socket()));
            // Not waiting on stdin for an Enter that will not come now.
            runtime.shutdown_background();
            heard
        }
        Command::Transcribe {
            wav: Some(wav),
            timings,
            chunk_ms,
        } => transcribe(&wav, timings, chunk_ms),
        Command::Herdr {
            action: HerdrAction::Install,
        } => callbox::herdr::install(),
        Command::Herdr {
            action: HerdrAction::Uninstall,
        } => callbox::herdr::uninstall(),
        Command::Models { part, fetch } => runtime.block_on(models(&Config::load(), part, fetch)),
        Command::Config { action: None } => {
            callbox::tui::run(runtime.handle().clone(), Config::load().base_url())
        }
        Command::Config {
            action: Some(ConfigAction::Get { key, json }),
        } => callbox::settings::get(key.as_deref(), json),
        Command::Config {
            action: Some(ConfigAction::Set { key, value }),
        } => callbox::settings::set(&key, &value),
        Command::Prompt => {
            out!("{}", mcp::instructions(Config::load().character.as_deref()));
            Ok(())
        }
        Command::Trusted => {
            if listen::grants::system().check().accessibility {
                Ok(())
            } else {
                anyhow::bail!("Accessibility is not granted")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The long help of `callbox run <part>`.
    fn run_help(part: &str) -> String {
        let mut help = Vec::new();
        Cli::command()
            .find_subcommand_mut("run")
            .unwrap()
            .find_subcommand_mut(part)
            .unwrap()
            .write_long_help(&mut help)
            .unwrap();
        String::from_utf8(help).unwrap()
    }

    #[tokio::test]
    async fn ctrl_c_stops_the_daemon() {
        let shutdown = CancellationToken::new();
        cancel_on(async { Ok(()) }, shutdown.clone()).await;
        assert!(shutdown.is_cancelled());
    }

    #[tokio::test]
    async fn a_ctrl_c_that_cannot_be_listened_for_does_not_stop_the_daemon() {
        let shutdown = CancellationToken::new();
        let no_console = async { Err(std::io::Error::other("no console")) };
        cancel_on(no_console, shutdown.clone()).await;
        assert!(!shutdown.is_cancelled(), "`callbox stop` still can");
    }

    #[test]
    fn run_takes_the_part_and_that_part_s_options() {
        let run = |args: &[&str]| Cli::try_parse_from(args).unwrap().command;
        assert!(matches!(
            run(&["callbox", "run"]),
            Command::Run {
                part: None,
                log_files: false
            }
        ));
        assert!(matches!(
            run(&["callbox", "run", "speech", "--serve-only"]),
            Command::Run {
                part: Some(RunPart::Speech {
                    serve_only: true,
                    ..
                }),
                ..
            }
        ));
        assert!(matches!(
            run(&[
                "callbox",
                "run",
                "dictation",
                "--no-keys",
                "--input",
                "a.wav"
            ]),
            Command::Run {
                part: Some(RunPart::Dictation { no_keys: true, .. }),
                ..
            }
        ));
        assert!(Cli::try_parse_from(["callbox", "run", "speech", "--no-keys"]).is_err());
        assert!(Cli::try_parse_from(["callbox", "run", "both"]).is_err());
    }

    #[test]
    fn the_key_commands_are_under_key() {
        for verb in ["press", "release", "toggle", "cancel"] {
            assert!(
                Cli::try_parse_from(["callbox", "key", verb]).is_ok(),
                "{verb}"
            );
        }
        assert!(Cli::try_parse_from(["callbox", "press"]).is_err());
    }

    /// The long help of `callbox` itself.
    fn help() -> String {
        let mut help = Vec::new();
        Cli::command().write_long_help(&mut help).unwrap();
        String::from_utf8(help).unwrap()
    }

    #[test]
    fn dictation_turns_dictation_on_or_off() {
        let parse = |args: &[&str]| Cli::try_parse_from(args).map(|cli| cli.command);
        assert!(matches!(
            parse(&["callbox", "dictation", "on"]),
            Ok(Command::Dictation { switch: Switch::On })
        ));
        assert!(matches!(
            parse(&["callbox", "dictation", "off"]),
            Ok(Command::Dictation {
                switch: Switch::Off
            })
        ));
        assert!(parse(&["callbox", "dictation"]).is_err(), "on or off");
        assert!(matches!(
            parse(&["callbox", "live"]),
            Ok(Command::Live { switch: None })
        ));
        assert!(matches!(
            parse(&["callbox", "live", "on"]),
            Ok(Command::Live {
                switch: Some(Switch::On)
            })
        ));
        assert!(matches!(
            parse(&["callbox", "live", "off"]),
            Ok(Command::Live {
                switch: Some(Switch::Off)
            })
        ));
        assert!(parse(&["callbox", "live", "now"]).is_err());
        assert!(parse(&["callbox", "dictation", "now"]).is_err());
        assert!(parse(&["callbox", "listen", "on"]).is_err(), "the old name");
        // The doc comment's period is clap's to drop here.
        assert!(
            help().contains(
                "  dictation   Turn dictation on or off, now and at every login. On starts callbox too if it isn't running\n"
            ),
            "{}",
            help()
        );
    }

    /// The parts are named as users know them wherever a command takes
    /// one: speech and dictation, never say and listen.
    #[test]
    fn a_part_is_named_speech_or_dictation() {
        let parse = |args: &[&str]| Cli::try_parse_from(args).map(|cli| cli.command);
        for old in ["say", "listen"] {
            assert!(parse(&["callbox", "run", old]).is_err(), "run {old}");
            assert!(parse(&["callbox", "models", old]).is_err(), "models {old}");
        }
        assert!(matches!(
            parse(&["callbox", "models", "speech"]),
            Ok(Command::Models {
                part: Some(Part::Speech),
                fetch: false
            })
        ));
        assert!(
            help().contains(
                "  status      Show callbox and each part: speech's agents and dictation's key\n"
            ),
            "{}",
            help()
        );
        let mut run = Vec::new();
        Cli::command()
            .find_subcommand_mut("run")
            .unwrap()
            .write_long_help(&mut run)
            .unwrap();
        let run = String::from_utf8(run).unwrap();
        for line in [
            "  speech     speech alone, the MCP server agents speak through",
            "  dictation  dictation alone, the key that types what you say",
        ] {
            assert!(run.contains(line), "{line}: {run}");
        }
    }

    #[test]
    fn transcribe_hears_you_once_or_a_file() {
        let parse = |args: &[&str]| Cli::try_parse_from(args).map(|cli| cli.command);
        assert!(matches!(
            parse(&["callbox", "transcribe"]),
            Ok(Command::Transcribe {
                wav: None,
                timings: false,
                chunk_ms: 80
            })
        ));
        assert!(matches!(
            parse(&["callbox", "transcribe", "a.wav"]),
            Ok(Command::Transcribe { wav: Some(wav), timings: false, chunk_ms: 80 })
                if wav == Path::new("a.wav")
        ));
        assert!(matches!(
            parse(&[
                "callbox",
                "transcribe",
                "a.wav",
                "--timings",
                "--chunk-ms",
                "40"
            ]),
            Ok(Command::Transcribe {
                wav: Some(_),
                timings: true,
                chunk_ms: 40
            })
        ));
        assert!(
            parse(&["callbox", "transcribe", "--timings"]).is_err(),
            "callbox's log has a dictation's timings"
        );
        assert!(parse(&["callbox", "transcribe", "--chunk-ms", "40"]).is_err());
        assert!(
            parse(&["callbox", "transcribe", "a.wav", "--latency", "320"]).is_err(),
            "no latency now"
        );
        assert!(
            help().contains("  transcribe  Hear you once, or a WAV file, and print the words\n"),
            "{}",
            help()
        );
    }

    /// What only a compositor's binding or a script runs is left out of
    /// the help, and the device list is gone: no setting picks a device.
    #[test]
    fn key_and_models_are_hidden_and_devices_gone() {
        assert!(Cli::try_parse_from(["callbox", "key", "press"]).is_ok());
        assert!(Cli::try_parse_from(["callbox", "models", "--fetch"]).is_ok());
        assert!(Cli::try_parse_from(["callbox", "devices"]).is_err());
        let help = help();
        for hidden in ["key", "models", "devices"] {
            assert!(
                !help.contains(&format!("\n  {hidden} ")),
                "{hidden}: {help}"
            );
        }
    }

    #[test]
    fn models_takes_an_optional_part() {
        assert!(matches!(
            Cli::try_parse_from(["callbox", "models"]).unwrap().command,
            Command::Models {
                part: None,
                fetch: false
            }
        ));
        assert!(matches!(
            Cli::try_parse_from(["callbox", "models", "dictation", "--fetch"])
                .unwrap()
                .command,
            Command::Models {
                part: Some(Part::Dictation),
                fetch: true
            }
        ));
    }

    #[test]
    fn run_takes_a_hidden_flag_for_the_daemon_whose_console_is_hidden() {
        let run = |args: &[&str]| Cli::try_parse_from(args).unwrap().command;
        for args in [
            &["callbox", "run", "--log-files"][..],
            &["callbox", "run", "speech", "--log-files"],
            &["callbox", "run", "dictation", "--log-files"],
            &["callbox", "run", "--log-files", "dictation", "--no-keys"],
        ] {
            let told = run(args);
            assert!(
                matches!(
                    told,
                    Command::Run {
                        log_files: true,
                        ..
                    }
                ),
                "{args:?}"
            );
            assert!(is_daemon(&told), "{args:?}");
            assert_eq!(daemon(&told), Some(true), "{args:?}");
        }
        assert!(
            !is_daemon(&run(&[
                "callbox",
                "run",
                "speech",
                "--serve-only",
                "--log-files"
            ])),
            "evals keep their logs in the terminal"
        );

        for part in ["speech", "dictation"] {
            let help = run_help(part);
            assert!(!help.contains("log-files"), "hidden: {help}");
        }
    }

    #[test]
    fn run_takes_a_hidden_serve_only_flag_that_never_logs_to_files() {
        let run = |args: &[&str]| Cli::try_parse_from(args).unwrap().command;
        assert!(matches!(
            run(&["callbox", "run", "speech"]),
            Command::Run {
                part: Some(RunPart::Speech {
                    serve_only: false,
                    speak_log: None,
                }),
                log_files: false,
            }
        ));
        let serve_only = run(&["callbox", "run", "speech", "--serve-only"]);
        assert!(matches!(
            serve_only,
            Command::Run {
                part: Some(RunPart::Speech {
                    serve_only: true,
                    speak_log: None,
                }),
                log_files: false,
            }
        ));
        assert!(!is_daemon(&serve_only), "launchd never runs it");
        assert!(is_daemon(&run(&["callbox", "run"])));
        assert!(is_daemon(&run(&["callbox", "run", "speech"])));
        assert!(is_daemon(&run(&["callbox", "run", "dictation"])));
        assert_eq!(daemon(&run(&["callbox", "run"])), Some(false));
        assert!(!is_daemon(&run(&["callbox", "status"])));

        let help = run_help("speech");
        assert!(!help.contains("serve-only"), "hidden: {help}");
    }

    /// The speak log is for the evals, which serve only.
    #[test]
    fn the_speak_log_is_hidden_and_goes_only_with_serve_only() {
        let run = |args: &[&str]| Cli::try_parse_from(args).unwrap().command;
        let logging = run(&[
            "callbox",
            "run",
            "speech",
            "--serve-only",
            "--speak-log",
            "speak.jsonl",
        ]);
        let Command::Run {
            part: Some(RunPart::Speech { speak_log, .. }),
            ..
        } = logging
        else {
            panic!("not run speech");
        };
        assert_eq!(speak_log, Some(PathBuf::from("speak.jsonl")));
        assert!(
            Cli::try_parse_from(["callbox", "run", "speech", "--speak-log", "speak.jsonl"])
                .is_err(),
            "only with --serve-only"
        );
        assert!(!run_help("speech").contains("speak-log"), "hidden");
    }

    #[test]
    fn start_and_stop_take_nothing() {
        assert!(matches!(
            Cli::try_parse_from(["callbox", "start"]).unwrap().command,
            Command::Start
        ));
        assert!(matches!(
            Cli::try_parse_from(["callbox", "stop"]).unwrap().command,
            Command::Stop
        ));
        for verb in ["start", "stop"] {
            for part in ["dictation", "speech", "both"] {
                assert!(
                    Cli::try_parse_from(["callbox", verb, part]).is_err(),
                    "{verb} {part}: `callbox dictation on` switches dictation"
                );
            }
        }
        assert!(Cli::try_parse_from(["callbox", "uninstall"]).is_err());
    }

    #[test]
    fn only_windows_has_the_hidden_command_that_supervises_the_daemon() {
        let parsed = Cli::try_parse_from(["callbox", "supervise"]);
        assert_eq!(parsed.is_ok(), cfg!(windows), "what its task runs there");
        #[cfg(windows)]
        {
            assert!(matches!(parsed.unwrap().command, Command::Supervise));
            assert!(
                Cli::try_parse_from(["callbox", "supervise", "speech"]).is_err(),
                "the one daemon's supervisor"
            );
        }

        let mut help = Vec::new();
        Cli::command().write_long_help(&mut help).unwrap();
        let help = String::from_utf8(help).unwrap();
        assert!(!help.contains("supervise"), "hidden: {help}");
    }

    /// What the daemon runs to see Accessibility as a fresh process does,
    /// under the name `listen::grants` runs it by, and never in the help.
    #[test]
    fn a_hidden_command_checks_accessibility_in_a_fresh_process() {
        let trusted = listen::grants::TRUSTED;
        assert!(matches!(
            Cli::try_parse_from(["callbox", trusted]).unwrap().command,
            Command::Trusted
        ));
        assert!(Cli::try_parse_from(["callbox", trusted, "now"]).is_err());
        let mut help = Vec::new();
        Cli::command().write_long_help(&mut help).unwrap();
        let help = String::from_utf8(help).unwrap();
        assert!(!help.contains(trusted), "hidden: {help}");
    }

    #[test]
    fn hush_takes_no_arguments() {
        assert!(matches!(
            Cli::try_parse_from(["callbox", "hush"]).unwrap().command,
            Command::Hush
        ));
        assert!(Cli::try_parse_from(["callbox", "hush", "now"]).is_err());
    }

    #[test]
    fn mute_takes_an_optional_span_or_time_and_unmute_nothing() {
        use say::mute::Time;
        use std::time::Duration;
        assert!(matches!(
            Cli::try_parse_from(["callbox", "mute"]).unwrap().command,
            Command::Mute { ending: None }
        ));
        assert!(matches!(
            Cli::try_parse_from(["callbox", "mute", "1h30m"]).unwrap().command,
            Command::Mute { ending: Some(Ending::After(s)) } if s == Duration::from_secs(5400)
        ));
        assert!(matches!(
            Cli::try_parse_from(["callbox", "mute", "7:00"])
                .unwrap()
                .command,
            Command::Mute {
                ending: Some(Ending::At(Time { hour: 7, minute: 0 }))
            }
        ));
        assert!(Cli::try_parse_from(["callbox", "mute", "soon"]).is_err());
        assert!(matches!(
            Cli::try_parse_from(["callbox", "unmute"]).unwrap().command,
            Command::Unmute
        ));
        assert!(Cli::try_parse_from(["callbox", "unmute", "extra"]).is_err());
    }

    #[test]
    fn say_takes_its_words_and_an_optional_voice() {
        let cli =
            Cli::try_parse_from(["callbox", "say", "--voice", "vera", "Right", "then,", "off"])
                .unwrap();
        let Command::Say {
            text,
            voice,
            language,
        } = cli.command
        else {
            panic!("not say");
        };
        assert_eq!(text, ["Right", "then,", "off"]);
        assert_eq!(voice.as_deref(), Some("vera"));
        assert_eq!(language, None);

        let cli = Cli::try_parse_from(["callbox", "say", "Right", "then."]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Say {
                voice: None,
                language: None,
                ..
            }
        ));
        assert!(Cli::try_parse_from(["callbox", "say"]).is_err(), "no words");
        assert!(
            Cli::try_parse_from(["callbox", "say", "--speed", "1.1", "hi"]).is_err(),
            "Pocket speaks at one pace"
        );
    }

    #[test]
    fn say_takes_an_optional_language_and_sends_it_to_the_daemon() {
        let cli =
            Cli::try_parse_from(["callbox", "say", "--language", "es", "Hola,", "ya", "está."])
                .unwrap();
        let Command::Say { text, language, .. } = cli.command else {
            panic!("not say");
        };
        assert_eq!(text, ["Hola,", "ya", "está."]);
        assert_eq!(language.as_deref(), Some("es"));
        assert!(Cli::try_parse_from(["callbox", "say", "--language"]).is_err());

        assert_eq!(
            say_body(&text, None, language),
            serde_json::json!({
                "text": "Hola, ya está.",
                "voice": null,
                "language": "es",
            })
        );
    }

    #[test]
    fn clone_takes_a_name_and_an_optional_file() {
        let parse = |args: &[&str]| Cli::try_parse_from(args).map(|cli| cli.command);
        assert!(matches!(
            parse(&["callbox", "clone", "me", "--from", "me.wav"]),
            Ok(Command::Clone { name, from: Some(from) })
                if name == "me" && from == Path::new("me.wav")
        ));
        assert!(matches!(
            parse(&["callbox", "clone", "me"]),
            Ok(Command::Clone { from: None, .. })
        ));
        assert!(parse(&["callbox", "clone"]).is_err(), "no name");
        assert!(
            parse(&["callbox", "clone", "me", "--from"]).is_err(),
            "no file"
        );
        let mut help = Vec::new();
        Cli::command().write_long_help(&mut help).unwrap();
        let help = String::from_utf8(help).unwrap();
        assert!(
            help.contains("  clone       Make a voice of your own from a recording\n"),
            "{help}"
        );
    }

    #[test]
    fn status_takes_an_optional_json_flag() {
        assert!(matches!(
            Cli::try_parse_from(["callbox", "status"]).unwrap().command,
            Command::Status { json: false }
        ));
        assert!(matches!(
            Cli::try_parse_from(["callbox", "status", "--json"])
                .unwrap()
                .command,
            Command::Status { json: true }
        ));
    }

    /// `callbox config` alone opens the screen; `get` and `set` go without it.
    #[test]
    fn config_takes_get_or_set_or_nothing() {
        let parse = |args: &[&str]| Cli::try_parse_from(args).map(|cli| cli.command);
        assert!(matches!(
            parse(&["callbox", "config"]),
            Ok(Command::Config { action: None })
        ));
        assert!(matches!(
            parse(&["callbox", "config", "get"]),
            Ok(Command::Config {
                action: Some(ConfigAction::Get {
                    key: None,
                    json: false
                })
            })
        ));
        assert!(matches!(
            parse(&["callbox", "config", "get", "speech.voice", "--json"]),
            Ok(Command::Config {
                action: Some(ConfigAction::Get { key: Some(key), json: true })
            }) if key == "speech.voice"
        ));
        assert!(matches!(
            parse(&["callbox", "config", "set", "speech.voice", "vera"]),
            Ok(Command::Config {
                action: Some(ConfigAction::Set { key, value })
            }) if key == "speech.voice" && value == "vera"
        ));
        assert!(
            parse(&["callbox", "config", "set", "speech.voice"]).is_err(),
            "no value"
        );
        assert!(
            matches!(
                parse(&["callbox", "config", "set", "dictation.background.volume", "-1"]),
                Ok(Command::Config {
                    action: Some(ConfigAction::Set { value, .. })
                }) if value == "-1"
            ),
            "refused as a value, not taken for a flag"
        );
        assert!(matches!(
            parse(&["callbox", "config", "set", "speech.character", ""]),
            Ok(Command::Config {
                action: Some(ConfigAction::Set { value, .. })
            }) if value.is_empty()
        ));
    }

    #[test]
    fn history_lists_the_dictations_as_json_numbered_as_copy_takes_them() {
        let entries = [
            listen::history::Entry {
                at: 1_761_580_000,
                text: "the words".into(),
            },
            listen::history::Entry {
                at: 1_761_570_000,
                text: "said \"earlier\"".into(),
            },
        ];
        let json: serde_json::Value =
            serde_json::from_str(&dictations(&entries, 1_761_580_240).unwrap()).unwrap();
        assert_eq!(
            json,
            serde_json::json!([
                {"number": 1, "at": 1_761_580_000, "ago": "4 min ago", "text": "the words"},
                {"number": 2, "at": 1_761_570_000, "ago": "2 h ago", "text": "said \"earlier\""},
            ])
        );
        assert_eq!(dictations(&[], 0).unwrap(), "[]");
    }

    #[test]
    fn history_lists_copies_or_clears_the_dictations() {
        let parse = |args: &[&str]| Cli::try_parse_from(args).map(|cli| cli.command);
        assert!(matches!(
            parse(&["callbox", "history"]),
            Ok(Command::History {
                action: None,
                json: false
            })
        ));
        assert!(matches!(
            parse(&["callbox", "history", "--json"]),
            Ok(Command::History {
                action: None,
                json: true
            })
        ));
        assert!(matches!(
            parse(&["callbox", "history", "copy"]),
            Ok(Command::History {
                action: Some(HistoryAction::Copy { number: 1 }),
                ..
            })
        ));
        assert!(matches!(
            parse(&["callbox", "history", "copy", "3"]),
            Ok(Command::History {
                action: Some(HistoryAction::Copy { number: 3 }),
                ..
            })
        ));
        assert!(matches!(
            parse(&["callbox", "history", "clear"]),
            Ok(Command::History {
                action: Some(HistoryAction::Clear),
                ..
            })
        ));
        assert!(
            parse(&["callbox", "history", "--json", "clear"]).is_err(),
            "nothing to list once cleared"
        );
        assert!(parse(&["callbox", "history", "--clear"]).is_err());
        assert!(parse(&["callbox", "copy"]).is_err(), "under history now");
    }

    /// say refuses a voice as it would a setting in the file; on the
    /// command line the flag is named instead.
    #[test]
    fn a_refused_voice_names_its_flag() {
        let bad_voice = say::config::Overrides::new(Some("xx_nobody"), None).unwrap_err();
        assert_eq!(
            refused(&bad_voice),
            "--voice \"xx_nobody\" is not a voice (see `callbox config`)"
        );
        assert_eq!(
            refused("text is too long"),
            "text is too long",
            "others as they are"
        );
    }
}
