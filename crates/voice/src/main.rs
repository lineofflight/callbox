use clap::{CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use listen::ipc;
use say::config::Config;
use say::mcp::{self, Probe};
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio_util::sync::CancellationToken;
use tracing::info;
use voice::logging::{self, noted};
use voice::part::{self, Part};
use voice::{service, status};

#[derive(Parser)]
#[command(name = "voice", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

/// `Cli::parse()`, with "voice" and the tagline above the help: "voice"
/// in colour only when stdout is a real terminal and `NO_COLOR` is unset.
fn cli() -> Cli {
    let coloured = std::io::stdout().is_terminal() && !voice::tui::logo::no_color();
    let matches = Cli::command()
        .before_help(voice::tui::logo::banner(coloured))
        .help_template("{before-help}{usage-heading} {usage}\n\n{all-args}{after-help}")
        .get_matches();
    Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit())
}

#[derive(Subcommand)]
enum Command {
    /// Start a part in the background, now and at every login; both when
    /// none is named.
    Start {
        #[arg(value_enum)]
        part: Option<Part>,
    },
    /// Stop a part, and no longer start it at login; both when none is
    /// named.
    Stop {
        #[arg(value_enum)]
        part: Option<Part>,
    },
    /// Show each part: say's agents and listen's key.
    Status {
        /// Print say's raw `/health` response and listen's reply as JSON
        /// instead of a summary.
        #[arg(long)]
        json: bool,
    },
    /// Change settings.
    Config,
    /// Speak text, to audition a voice.
    Say {
        /// A voice id (browse them in `voice config`), over the configured
        /// one.
        #[arg(long, value_name = "ID")]
        voice: Option<String>,
        /// 0.7 to 1.5, over the configured speed.
        #[arg(long, value_name = "N")]
        speed: Option<f64>,
        /// The language the words are in, by its code, as `say` takes
        /// it; English when missing or not one say speaks.
        #[arg(long, value_name = "CODE")]
        language: Option<String>,
        /// What to say.
        #[arg(required = true)]
        text: Vec<String>,
    },
    /// Stop what is being said, and drop what is queued.
    Hush,
    /// Silence agents, for a while or until unmuted.
    Mute {
        /// How long, such as 30m, 1h or 1h30m.
        #[arg(value_name = "FOR", value_parser = say::mute::parse)]
        span: Option<Duration>,
    },
    /// Let agents speak again.
    Unmute,
    /// List the last dictations, newest first.
    History {
        /// Forget them all.
        #[arg(long)]
        clear: bool,
    },
    /// Copy a dictation to the clipboard: the last, or the one with this
    /// number in `voice history`.
    Copy {
        #[arg(default_value_t = 1)]
        number: usize,
    },
    /// Press, release, tap or cancel listen's key, for a key bound in a
    /// compositor.
    Key {
        #[arg(value_enum)]
        verb: Verb,
    },
    /// Hear a WAV file as listen would and print the text, with timings.
    Transcribe {
        wav: PathBuf,
        /// 640 or 320 ms.
        #[arg(long, value_name = "MS")]
        latency: Option<u32>,
        /// Milliseconds of audio per push, as a microphone would deliver
        /// it.
        #[arg(long, default_value_t = 80, value_name = "MS")]
        chunk_ms: u32,
    },
    /// Show each part's models, present or missing; --fetch gets what is
    /// missing.
    Models {
        /// One part's models; both parts' when none is named.
        part: Option<Part>,
        /// Download what is missing.
        #[arg(long)]
        fetch: bool,
    },
    /// List audio devices.
    Devices,
    /// Run a part in the foreground.
    Run {
        #[command(subcommand)]
        part: RunPart,
    },
    /// Run a part's daemon, and again whenever it ends any way but
    /// cleanly: what the task that starts the part at logon runs, since
    /// Task Scheduler will not do it. The Mac has launchd for this.
    #[cfg(windows)]
    #[command(hide = true)]
    Supervise {
        #[arg(value_enum)]
        part: Part,
    },
    /// Print the prompt say gives agents, for clients that drop it.
    #[command(hide = true)]
    Prompt {
        /// Instead, one JSON line per persona: its accent, a voice with
        /// that accent, and the persona text. For the persona test.
        #[arg(long)]
        personas: bool,
    },
}

/// The part `voice run` runs, with its own options.
#[derive(Subcommand)]
enum RunPart {
    /// say, the MCP server agents speak through.
    Say {
        /// Serve only the MCP server, for evals: no models or audio, and
        /// `say` plays nothing.
        #[arg(long, hide = true)]
        serve_only: bool,
        /// With `--serve-only`, append each `say` to this file as a line
        /// of JSON, for the evals to read.
        #[arg(long, hide = true, requires = "serve_only", value_name = "FILE")]
        speak_log: Option<PathBuf>,
        /// Log to the daily files even with a terminal on stdout. The
        /// supervisor Windows starts the daemon from asks for it: its
        /// console is hidden, and still counts as one.
        #[arg(long, hide = true)]
        log_files: bool,
    },
    /// listen, the key that types what you say.
    Listen {
        /// Hear this WAV file, from its start, at each dictation.
        #[arg(long, value_name = "WAV")]
        input: Option<PathBuf>,
        /// Append what would be typed to this file instead of typing it.
        #[arg(long, value_name = "FILE")]
        output: Option<PathBuf>,
        /// Don't watch the key; only `voice key press` and the like
        /// start a dictation.
        #[arg(long)]
        no_keys: bool,
        /// Log to the daily files even with a terminal on stdout.
        #[arg(long, hide = true)]
        log_files: bool,
    },
}

/// What `voice key` does to listen's key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "lower")]
enum Verb {
    /// Press the key.
    Press,
    /// Release the key.
    Release,
    /// Tap the key: start a dictation, or stop the one running.
    Toggle,
    /// Cancel the dictation running, as Esc does.
    Cancel,
}

impl Verb {
    fn command(self) -> ipc::Command {
        match self {
            Verb::Press => ipc::Command::Press,
            Verb::Release => ipc::Command::Release,
            Verb::Toggle => ipc::Command::Toggle,
            Verb::Cancel => ipc::Command::Cancel,
        }
    }
}

/// Cancels `shutdown` when `signal`, a Ctrl+C, comes. An error is the
/// handler failing to register, as it may for a daemon with no console:
/// then no Ctrl+C will come, and `voice stop` is what shuts it down.
async fn cancel_on(signal: impl Future<Output = std::io::Result<()>>, shutdown: CancellationToken) {
    match signal.await {
        Ok(()) => shutdown.cancel(),
        Err(e) => tracing::warn!("Ctrl+C will not stop say: {e}"),
    }
}

async fn run(config: Config) -> anyhow::Result<()> {
    use say::engine::Output;

    match mcp::probe(config.port).await {
        Probe::Running(v) => {
            match mcp::starting(&v) {
                Some(doing) => println!("say is already starting (pid {}): {doing}", v["pid"]),
                None => println!("say is already running (pid {})", v["pid"]),
            }
            return Ok(());
        }
        Probe::Foreign => anyhow::bail!(
            "port {} is held by another service; stop it first",
            config.port
        ),
        Probe::Free => {}
    }
    let listener = mcp::bind(config.port).await?;
    let shutdown = CancellationToken::new();
    tokio::spawn(cancel_on(tokio::signal::ctrl_c(), shutdown.clone()));
    // Served before the models download and load, which takes seconds,
    // or minutes the first time: an agent that connects meanwhile keeps
    // say for its session, and what it says while they load plays once
    // they have. `voice status` and `voice stop` see a daemon starting.
    let startup = mcp::Startup::default();
    let pending = Arc::new(say::engine::Pending::default());
    let player: Arc<dyn Output> = Arc::new(say::audio::playback::Player::new()?);
    let agents = say::agents::AgentHosts::open(say::models::cache_dir()?.join("agents.json"));
    agents.spawn_refresher();
    let projects = Arc::new(say::project::Projects::live(&config));
    let recorder = say::store::spawn(say::db::path());
    let speech = Arc::new(say::speech::Speech::recording(
        pending.clone(),
        player,
        config.speak_max_chars,
        config.voice,
        recorder,
    ));
    let router = mcp::router(
        speech,
        agents,
        projects,
        &config,
        startup.clone(),
        shutdown.clone(),
    );
    let server = tokio::spawn(mcp::serve(listener, router, shutdown.clone()));
    info!(
        "say serving at {}/mcp while the models load",
        config.base_url()
    );
    let loaded = tokio::select! {
        loaded = load(&config, &startup) => loaded,
        () = shutdown.cancelled() => {
            info!("stopped while starting");
            return server.await?;
        }
    };
    let kokoro = match loaded {
        Ok(kokoro) => kokoro,
        // Nothing to speak with: down, as when nothing was served yet.
        Err(e) => {
            shutdown.cancel();
            let _ = server.await;
            return Err(e);
        }
    };
    pending.set(Arc::new(kokoro));
    startup.ready();
    info!("say ready at {}/mcp", config.base_url());
    server.await?
}

/// The MCP server alone, as `run` serves it once started, for evals: the
/// instructions for the configured voice and `say` with its usual
/// replies, but no models, audio output or stats, so nothing is heard.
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
        shutdown.clone(),
    );
    info!("say serving only at {}/mcp", config.base_url());
    mcp::serve(listener, router, shutdown).await
}

/// Downloads the models `config` needs that are missing, noting how far
/// it has got in `startup`, then loads Kokoro.
async fn load(config: &Config, startup: &mcp::Startup) -> anyhow::Result<say::tts::kokoro::Kokoro> {
    let mut print = progress_printer();
    say::models::ensure_all(config.voice, &mut |model, done, total| {
        startup.downloading(model, done, total);
        print(model, done, total);
    })
    .await?;
    startup.loading();

    let started = Instant::now();
    let voice = config.voice;
    let runtime = tokio::runtime::Handle::current();
    let vocabulary = config.vocabulary.clone();
    let kokoro = tokio::task::spawn_blocking(move || {
        use say::engine::Tts;
        // Other voices, such as a project's, are fetched by the speech
        // worker the first time they speak.
        let kokoro = say::tts::kokoro::Kokoro::load(&say::models::path("kokoro")?, move |voice| {
            runtime.block_on(say::models::ensure_voice(voice))
        })?
        .saying(vocabulary);
        kokoro.prepare(voice)?;
        anyhow::Ok(kokoro)
    })
    .await??;
    info!(
        "models loaded in {:?}; voice {} at speed {}",
        started.elapsed(),
        voice.id,
        config.speed
    );
    Ok(kokoro)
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

/// listen's models first, then the daemon, until it is stopped.
fn run_listen(
    input: Option<PathBuf>,
    output: Option<PathBuf>,
    no_keys: bool,
) -> anyhow::Result<()> {
    listen::models::ensure(&common::paths::cache_dir())?;
    listen::daemon::run(listen::daemon::Options {
        input,
        output,
        no_keys,
    })
}

/// Each part, as `status::summary` reads them; with `json`, say's raw
/// `/health` response and listen's reply, null for a part not running.
async fn status(config: &Config, json: bool) -> anyhow::Result<()> {
    let say = mcp::probe(config.port).await;
    let listen = ipc::send(&common::paths::socket(), ipc::Command::Status).ok();
    if json {
        /// Both parts as `--json` prints them, say first.
        #[derive(serde::Serialize)]
        struct Both<'a> {
            say: Option<&'a serde_json::Value>,
            listen: Option<&'a str>,
        }
        let say = match &say {
            Probe::Running(health) => Some(health),
            Probe::Free | Probe::Foreign => None,
        };
        let listen = listen.as_deref();
        println!("{}", serde_json::to_string_pretty(&Both { say, listen })?);
        return Ok(());
    }
    let listen = listen.as_deref();
    println!(
        "{}",
        match &say {
            Probe::Running(health) => status::summary(Some(health), listen),
            Probe::Free => status::summary(None, listen),
            Probe::Foreign => status::held(config.port, listen),
        }
    );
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
/// and silences `say` for `span`, or until `voice unmute` or a restart.
async fn mute(config: &Config, span: Option<Duration>) -> anyhow::Result<()> {
    let path = match span {
        Some(span) => format!("/mute?seconds={}", span.as_secs()),
        None => "/mute".to_string(),
    };
    post(config, &path)
        .await?
        .send()
        .await?
        .error_for_status()?;
    match span {
        Some(span) => println!("Agents are muted for {}.", say::mute::words(span)),
        None => println!("Agents are muted until `voice unmute` or a restart."),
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
    println!("Agents are unmuted.");
    Ok(())
}

/// The `/say` request for `text` and the options given with it.
fn say_body(
    text: &[String],
    voice: Option<String>,
    speed: Option<f64>,
    language: Option<String>,
) -> serde_json::Value {
    serde_json::json!({
        "text": text.join(" "),
        "voice": voice,
        "speed": speed,
        "language": language,
    })
}

/// Queues `text` behind any agent speech. Quiet unless it is refused.
async fn say(
    config: &Config,
    text: &[String],
    voice: Option<String>,
    speed: Option<f64>,
    language: Option<String>,
) -> anyhow::Result<()> {
    // Checked here too: JSON has no nan or infinity; either would arrive as
    // no speed at all.
    if let Err(e) = say::config::Overrides::new(voice.as_deref(), speed, None) {
        anyhow::bail!("{}", refused(&e));
    }
    let response = post(config, "/say")
        .await?
        .json(&say_body(text, voice, speed, language))
        .send()
        .await?;
    if !response.status().is_success() {
        anyhow::bail!("{}", refused(response.text().await?.trim_end()));
    }
    Ok(())
}

/// `message`, a refusal of `--voice` or `--speed`, named for the flag it
/// came from: say words it for a setting in the file (`voice: …`), which
/// behind `voice:` on the command line would read as a stutter.
fn refused(message: &str) -> String {
    for setting in ["voice", "speed"] {
        if let Some(rest) = message.strip_prefix(&format!("{setting}: ")) {
            return format!("--{setting} {rest}");
        }
    }
    message.to_string()
}

/// A POST to `path` on the running daemon; an error, as `running` says
/// it, when there is none to take it.
async fn post(config: &Config, path: &str) -> anyhow::Result<reqwest::RequestBuilder> {
    running(config).await?;
    Ok(mcp::client(None).post(format!("{}{path}", config.base_url())))
}

/// An error saying say is not running, and how to start it, when no
/// daemon is; or what it is doing while it starts.
async fn running(config: &Config) -> anyhow::Result<()> {
    let Probe::Running(health) = mcp::probe(config.port).await else {
        anyhow::bail!("say is not running; `voice start say` starts it");
    };
    if let Some(doing) = mcp::starting(&health) {
        anyhow::bail!("say is still starting: {doing}");
    }
    Ok(())
}

/// Each chosen part's models, present or missing, after fetching what is
/// missing when asked to.
async fn models(config: &Config, part: Option<Part>, fetch: bool) -> anyhow::Result<()> {
    for part in part::chosen(part) {
        match part {
            Part::Say => say_models(config, fetch).await?,
            Part::Listen => listen_models(fetch)?,
        }
    }
    Ok(())
}

/// say's models as `psst models` listed them, each by name and path, or
/// missing and how to fetch it.
async fn say_models(config: &Config, fetch: bool) -> anyhow::Result<()> {
    if fetch {
        say::models::ensure_all(config.voice, &mut progress_printer()).await?;
        say::models::ensure_dictionary(&mut progress_printer()).await?;
    }
    let dir = say::models::cache_dir()?;
    let mut rows: Vec<(&str, PathBuf)> = say::models::required(config.voice)
        .iter()
        .map(|m| (m.name, dir.join(m.file.as_ref())))
        .collect();
    rows.push((say::models::DICTIONARY.name, say::models::dictionary_dir()?));
    for (name, path) in rows {
        if path.exists() {
            println!("{name:<10} {}", path.display());
        } else {
            println!("{name:<10} missing: run `voice models say --fetch`");
        }
    }
    Ok(())
}

/// listen's model as `dictation models` listed it: where it is and
/// whether it is whole.
fn listen_models(fetch: bool) -> anyhow::Result<()> {
    let dir = common::paths::cache_dir();
    if fetch {
        listen::models::fetch(&dir)?;
    }
    println!("models in {}", dir.display());
    for (name, whole) in listen::tui::status::models() {
        println!(
            "  {name:14} {}",
            if whole {
                "present"
            } else {
                "missing: run `voice models listen --fetch`"
            }
        );
    }
    Ok(())
}

/// The dictations kept, newest first; or, with `clear`, none any more.
fn history(clear: bool) -> anyhow::Result<()> {
    let path = common::paths::history_file();
    if clear {
        listen::history::clear(&path)?;
        println!("the dictations kept are forgotten");
        return Ok(());
    }
    let entries = listen::history::load(&path);
    if entries.is_empty() {
        let (config, _) = listen::config::Config::load(&common::paths::config_file());
        if config.history {
            println!("no dictations yet");
        } else {
            println!("history is off; turn it on in `voice config`");
        }
        return Ok(());
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    for (i, entry) in entries.iter().enumerate() {
        println!(
            "{:>2}  {:<11} {}",
            i + 1,
            listen::history::ago(entry.at, now),
            entry.text
        );
    }
    Ok(())
}

/// Dictation `number` in `voice history`, to the clipboard.
fn copy(number: usize) -> anyhow::Result<()> {
    use anyhow::Context;
    let entries = listen::history::load(&common::paths::history_file());
    let entry = number
        .checked_sub(1)
        .and_then(|i| entries.get(i))
        .with_context(|| format!("there is no dictation {number}; see `voice history`"))?;
    listen::history::copy(&entry.text)?;
    println!("copied dictation {number}");
    Ok(())
}

/// `command` to the running listen, which answers "ok" or why not.
fn tell(command: ipc::Command) -> anyhow::Result<()> {
    let reply = ipc::send(&common::paths::socket(), command)?;
    if reply != "ok" {
        anyhow::bail!("{reply}");
    }
    Ok(())
}

/// Hears `wav` through listen's recogniser as the daemon would, printing
/// the text, then the timings to stderr.
fn transcribe(wav: &Path, latency: Option<u32>, chunk_ms: u32) -> anyhow::Result<()> {
    use listen::engine::{self, SAMPLE_RATE};
    let (config, _) = listen::config::Config::load(&common::paths::config_file());
    let latency = latency.unwrap_or(config.latency);
    let samples = engine::read_wav(wav)?;
    let seconds = samples.len() as f32 / SAMPLE_RATE as f32;

    let loading = Instant::now();
    let mut engine = engine::load(latency, &common::paths::cache_dir())?;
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

    println!("{}", text.trim());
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

/// The daemon `command` runs, if it is one launchd or Task Scheduler
/// runs, and whether it was told `--log-files`: `voice run say` or `voice
/// run listen`, but never `--serve-only`.
fn daemon(command: &Command) -> Option<(Part, bool)> {
    match command {
        Command::Run {
            part:
                RunPart::Say {
                    serve_only: false,
                    log_files,
                    ..
                },
        } => Some((Part::Say, *log_files)),
        Command::Run {
            part: RunPart::Listen { log_files, .. },
        } => Some((Part::Listen, *log_files)),
        _ => None,
    }
}

/// Whether `command` is a daemon the service manager runs.
#[cfg(test)]
fn is_daemon(command: &Command) -> bool {
    daemon(command).is_some()
}

/// The part whose daily log files `command` writes, if it is that
/// part's daemon and stdout is no terminal, or it was told to; on
/// Windows also the part's supervisor, which says what became of the
/// daemon in the daemon's log.
fn log_files(command: &Command) -> Option<Part> {
    #[cfg(windows)]
    if let Command::Supervise { part } = command {
        return Some(*part);
    }
    let (part, forced) = daemon(command)?;
    logging::to_files(true, forced, std::io::stdout().is_terminal()).then_some(part)
}

/// `verb` for each of `part::chosen(part)`, say first, listen's turn
/// coming whatever became of say's: one error naming each part that
/// failed.
async fn each<F>(part: Option<Part>, verb: impl Fn(Part) -> F) -> anyhow::Result<()>
where
    F: Future<Output = anyhow::Result<()>>,
{
    let mut results = Vec::new();
    for part in part::chosen(part) {
        results.push((part, verb(part).await));
    }
    service::all(results)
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
        .with_ansi(files.is_none())
        .with_writer(log)
        .init();
    if let Err(e) = dispatch(cli.command) {
        fail(&e);
    }
}

/// Prints `error` as `voice: <error>` to stderr and exits with status 1.
fn fail(error: &anyhow::Error) -> ! {
    eprintln!("voice: {error:#}");
    std::process::exit(1)
}

fn dispatch(command: Command) -> anyhow::Result<()> {
    // say's commands talk to its daemon over HTTP; listen's over its
    // socket, with no runtime needed, and its daemon runs on this thread.
    let runtime = tokio::runtime::Runtime::new()?;
    match command {
        Command::Run {
            part:
                RunPart::Say {
                    serve_only: false,
                    log_files,
                    ..
                },
        } => noted(runtime.block_on(run(Config::load())), log_files),
        Command::Run {
            part:
                RunPart::Say {
                    serve_only: true,
                    speak_log,
                    ..
                },
        } => runtime.block_on(serve_only(Config::load(), speak_log)),
        Command::Run {
            part:
                RunPart::Listen {
                    input,
                    output,
                    no_keys,
                    log_files,
                },
        } => noted(run_listen(input, output, no_keys), log_files),
        Command::Start { part } => runtime.block_on(each(part, service::start)),
        Command::Stop { part } => runtime.block_on(each(part, service::stop)),
        #[cfg(windows)]
        Command::Supervise { part } => noted(service::supervise(part), true),
        Command::Status { json } => runtime.block_on(status(&Config::load(), json)),
        Command::Hush => runtime.block_on(hush(&Config::load())),
        Command::Mute { span } => runtime.block_on(mute(&Config::load(), span)),
        Command::Unmute => runtime.block_on(unmute(&Config::load())),
        Command::Say {
            text,
            voice,
            speed,
            language,
        } => runtime.block_on(say(&Config::load(), &text, voice, speed, language)),
        Command::History { clear } => history(clear),
        Command::Copy { number } => copy(number),
        Command::Key { verb } => tell(verb.command()),
        Command::Transcribe {
            wav,
            latency,
            chunk_ms,
        } => transcribe(&wav, latency, chunk_ms),
        Command::Models { part, fetch } => runtime.block_on(models(&Config::load(), part, fetch)),
        Command::Config => {
            let config = Config::load();
            // A listen setting saved applies once its daemon starts again.
            if voice::tui::run(runtime.handle().clone(), config.base_url())? {
                println!("{}", service::restart(Part::Listen)?);
            }
            Ok(())
        }
        Command::Devices => {
            print!("{}", say::audio::playback::list_devices()?);
            Ok(())
        }
        Command::Prompt { personas: false } => {
            println!("{}", mcp::instructions(Config::load().voice.accent()));
            Ok(())
        }
        Command::Prompt { personas: true } => {
            for line in mcp::personas() {
                println!("{line}");
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The long help of `voice run <part>`.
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
        assert!(!shutdown.is_cancelled(), "`voice stop` still can");
    }

    #[test]
    fn run_takes_the_part_and_that_part_s_options() {
        let run = |args: &[&str]| Cli::try_parse_from(args).unwrap().command;
        assert!(matches!(
            run(&["voice", "run", "say", "--serve-only"]),
            Command::Run {
                part: RunPart::Say {
                    serve_only: true,
                    ..
                }
            }
        ));
        assert!(matches!(
            run(&["voice", "run", "listen", "--no-keys", "--input", "a.wav"]),
            Command::Run {
                part: RunPart::Listen { no_keys: true, .. }
            }
        ));
        assert!(Cli::try_parse_from(["voice", "run"]).is_err());
        assert!(Cli::try_parse_from(["voice", "run", "say", "--no-keys"]).is_err());
    }

    #[test]
    fn the_key_commands_are_under_key() {
        for verb in ["press", "release", "toggle", "cancel"] {
            assert!(
                Cli::try_parse_from(["voice", "key", verb]).is_ok(),
                "{verb}"
            );
        }
        assert!(Cli::try_parse_from(["voice", "press"]).is_err());
    }

    #[test]
    fn models_takes_an_optional_part() {
        assert!(matches!(
            Cli::try_parse_from(["voice", "models"]).unwrap().command,
            Command::Models {
                part: None,
                fetch: false
            }
        ));
        assert!(matches!(
            Cli::try_parse_from(["voice", "models", "listen", "--fetch"])
                .unwrap()
                .command,
            Command::Models {
                part: Some(Part::Listen),
                fetch: true
            }
        ));
    }

    #[test]
    fn run_takes_a_hidden_flag_for_the_daemon_whose_console_is_hidden() {
        let run = |args: &[&str]| Cli::try_parse_from(args).unwrap().command;
        let told = run(&["voice", "run", "say", "--log-files"]);
        assert!(matches!(
            told,
            Command::Run {
                part: RunPart::Say {
                    serve_only: false,
                    speak_log: None,
                    log_files: true,
                }
            }
        ));
        assert!(is_daemon(&told));
        assert_eq!(daemon(&told), Some((Part::Say, true)));
        assert!(
            !is_daemon(&run(&[
                "voice",
                "run",
                "say",
                "--serve-only",
                "--log-files"
            ])),
            "evals keep their logs in the terminal"
        );
        let listen = run(&["voice", "run", "listen", "--log-files"]);
        assert!(matches!(
            listen,
            Command::Run {
                part: RunPart::Listen {
                    log_files: true,
                    ..
                }
            }
        ));
        assert_eq!(daemon(&listen), Some((Part::Listen, true)));

        for part in ["say", "listen"] {
            let help = run_help(part);
            assert!(!help.contains("log-files"), "hidden: {help}");
        }
    }

    #[test]
    fn run_takes_a_hidden_serve_only_flag_that_never_logs_to_files() {
        let run = |args: &[&str]| Cli::try_parse_from(args).unwrap().command;
        assert!(matches!(
            run(&["voice", "run", "say"]),
            Command::Run {
                part: RunPart::Say {
                    serve_only: false,
                    speak_log: None,
                    log_files: false,
                }
            }
        ));
        let serve_only = run(&["voice", "run", "say", "--serve-only"]);
        assert!(matches!(
            serve_only,
            Command::Run {
                part: RunPart::Say {
                    serve_only: true,
                    speak_log: None,
                    log_files: false,
                }
            }
        ));
        assert!(!is_daemon(&serve_only), "launchd never runs it");
        assert!(is_daemon(&run(&["voice", "run", "say"])));
        assert!(is_daemon(&run(&["voice", "run", "listen"])));
        assert!(!is_daemon(&run(&["voice", "status"])));

        let help = run_help("say");
        assert!(!help.contains("serve-only"), "hidden: {help}");
    }

    /// The speak log is for the evals, which serve only.
    #[test]
    fn the_speak_log_is_hidden_and_goes_only_with_serve_only() {
        let run = |args: &[&str]| Cli::try_parse_from(args).unwrap().command;
        let logging = run(&[
            "voice",
            "run",
            "say",
            "--serve-only",
            "--speak-log",
            "speak.jsonl",
        ]);
        let Command::Run {
            part: RunPart::Say { speak_log, .. },
        } = logging
        else {
            panic!("not run say");
        };
        assert_eq!(speak_log, Some(PathBuf::from("speak.jsonl")));
        assert!(
            Cli::try_parse_from(["voice", "run", "say", "--speak-log", "speak.jsonl"]).is_err(),
            "only with --serve-only"
        );
        assert!(!run_help("say").contains("speak-log"), "hidden");
    }

    #[test]
    fn start_and_stop_take_a_part_or_none() {
        assert!(matches!(
            Cli::try_parse_from(["voice", "start"]).unwrap().command,
            Command::Start { part: None }
        ));
        assert!(matches!(
            Cli::try_parse_from(["voice", "stop", "listen"])
                .unwrap()
                .command,
            Command::Stop {
                part: Some(Part::Listen)
            }
        ));
        assert!(matches!(
            Cli::try_parse_from(["voice", "start", "say"])
                .unwrap()
                .command,
            Command::Start {
                part: Some(Part::Say)
            }
        ));
        assert!(matches!(
            Cli::try_parse_from(["voice", "stop"]).unwrap().command,
            Command::Stop { part: None }
        ));
        assert!(Cli::try_parse_from(["voice", "start", "both"]).is_err());
        assert!(Cli::try_parse_from(["voice", "uninstall"]).is_err());
    }

    #[test]
    fn only_windows_has_the_hidden_command_that_supervises_the_daemon() {
        let parsed = Cli::try_parse_from(["voice", "supervise", "say"]);
        assert_eq!(parsed.is_ok(), cfg!(windows), "what its task runs there");
        #[cfg(windows)]
        {
            assert!(matches!(
                parsed.unwrap().command,
                Command::Supervise { part: Part::Say }
            ));
            assert!(
                Cli::try_parse_from(["voice", "supervise"]).is_err(),
                "one part's supervisor"
            );
        }

        let mut help = Vec::new();
        Cli::command().write_long_help(&mut help).unwrap();
        let help = String::from_utf8(help).unwrap();
        assert!(!help.contains("supervise"), "hidden: {help}");
    }

    #[test]
    fn hush_takes_no_arguments() {
        assert!(matches!(
            Cli::try_parse_from(["voice", "hush"]).unwrap().command,
            Command::Hush
        ));
        assert!(Cli::try_parse_from(["voice", "hush", "now"]).is_err());
    }

    #[test]
    fn mute_takes_an_optional_span_and_unmute_nothing() {
        assert!(matches!(
            Cli::try_parse_from(["voice", "mute"]).unwrap().command,
            Command::Mute { span: None }
        ));
        assert!(matches!(
            Cli::try_parse_from(["voice", "mute", "1h30m"]).unwrap().command,
            Command::Mute { span: Some(s) } if s == Duration::from_secs(5400)
        ));
        assert!(Cli::try_parse_from(["voice", "mute", "soon"]).is_err());
        assert!(matches!(
            Cli::try_parse_from(["voice", "unmute"]).unwrap().command,
            Command::Unmute
        ));
        assert!(Cli::try_parse_from(["voice", "unmute", "extra"]).is_err());
    }

    #[test]
    fn say_takes_its_words_and_an_optional_voice_and_speed() {
        let cli = Cli::try_parse_from([
            "voice",
            "say",
            "--voice",
            "bf_isabella",
            "--speed",
            "1.1",
            "Right",
            "then,",
            "off",
        ])
        .unwrap();
        let Command::Say {
            text,
            voice,
            speed,
            language,
        } = cli.command
        else {
            panic!("not say");
        };
        assert_eq!(text, ["Right", "then,", "off"]);
        assert_eq!((voice.as_deref(), speed), (Some("bf_isabella"), Some(1.1)));
        assert_eq!(language, None);

        let cli = Cli::try_parse_from(["voice", "say", "Right", "then."]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Say {
                voice: None,
                speed: None,
                language: None,
                ..
            }
        ));
        assert!(Cli::try_parse_from(["voice", "say"]).is_err(), "no words");
        assert!(Cli::try_parse_from(["voice", "say", "--speed", "fast", "hi"]).is_err());
    }

    #[test]
    fn say_takes_an_optional_language_and_sends_it_to_the_daemon() {
        let cli = Cli::try_parse_from(["voice", "say", "--language", "es", "Hola,", "ya", "está."])
            .unwrap();
        let Command::Say { text, language, .. } = cli.command else {
            panic!("not say");
        };
        assert_eq!(text, ["Hola,", "ya", "está."]);
        assert_eq!(language.as_deref(), Some("es"));
        assert!(Cli::try_parse_from(["voice", "say", "--language"]).is_err());

        assert_eq!(
            say_body(&text, None, None, language),
            serde_json::json!({
                "text": "Hola, ya está.",
                "voice": null,
                "speed": null,
                "language": "es",
            })
        );
    }

    #[test]
    fn status_takes_an_optional_json_flag() {
        assert!(matches!(
            Cli::try_parse_from(["voice", "status"]).unwrap().command,
            Command::Status { json: false }
        ));
        assert!(matches!(
            Cli::try_parse_from(["voice", "status", "--json"])
                .unwrap()
                .command,
            Command::Status { json: true }
        ));
    }

    /// listen's commands, as dictation took them.
    #[test]
    fn history_copy_and_transcribe_take_what_dictation_s_did() {
        assert!(matches!(
            Cli::try_parse_from(["voice", "history"]).unwrap().command,
            Command::History { clear: false }
        ));
        assert!(matches!(
            Cli::try_parse_from(["voice", "history", "--clear"])
                .unwrap()
                .command,
            Command::History { clear: true }
        ));
        assert!(matches!(
            Cli::try_parse_from(["voice", "copy"]).unwrap().command,
            Command::Copy { number: 1 }
        ));
        assert!(matches!(
            Cli::try_parse_from(["voice", "copy", "3"]).unwrap().command,
            Command::Copy { number: 3 }
        ));
        let Command::Transcribe {
            wav,
            latency,
            chunk_ms,
        } = Cli::try_parse_from(["voice", "transcribe", "a.wav", "--latency", "320"])
            .unwrap()
            .command
        else {
            panic!("not transcribe");
        };
        assert_eq!(wav, PathBuf::from("a.wav"));
        assert_eq!((latency, chunk_ms), (Some(320), 80));
        assert!(
            Cli::try_parse_from(["voice", "transcribe"]).is_err(),
            "no file"
        );
    }

    #[test]
    fn each_key_verb_is_listen_s_command() {
        assert_eq!(Verb::Press.command(), ipc::Command::Press);
        assert_eq!(Verb::Release.command(), ipc::Command::Release);
        assert_eq!(Verb::Toggle.command(), ipc::Command::Toggle);
        assert_eq!(Verb::Cancel.command(), ipc::Command::Cancel);
    }

    /// say refuses a voice or speed as it would a setting in the file; on
    /// the command line the flag is named instead.
    #[test]
    fn a_refused_voice_or_speed_names_its_flag() {
        let bad_voice = say::config::Overrides::new(Some("xx_nobody"), None, None).unwrap_err();
        assert_eq!(
            refused(&bad_voice),
            "--voice \"xx_nobody\" is not a Kokoro voice (see `voice config`)"
        );
        let bad_speed = say::config::Overrides::new(None, Some(9.0), None).unwrap_err();
        assert!(bad_speed.starts_with("speed: "), "{bad_speed}");
        assert!(
            refused(&bad_speed).starts_with("--speed 9"),
            "{}",
            refused(&bad_speed)
        );
        assert_eq!(
            refused("text is too long"),
            "text is too long",
            "others as they are"
        );
    }
}
