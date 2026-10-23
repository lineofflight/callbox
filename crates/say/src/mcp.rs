//! Embedded MCP server: the `say` tool, the dual-channel instructions,
//! `/health`, `/say`, `/hush`, `/mute`, `/unmute`, `/shutdown`, the loopback-only
//! guard, the same-user guard, and agent tracking. While the models
//! download and load, the port answers as `Startup` does, so say is known
//! to be starting.
//! Each agent speaks, and gets instructions for, its effective voice: its
//! project's settings over the user's. `say` and `/say` take the
//! language of their text, English unless they name another say speaks.

use crate::agents::{AgentHosts, Pid};
use crate::config::{Config, Overrides};
use crate::language::Language;
use crate::project::{Effective, Projects};
use crate::speech::{InvalidText, Speech};
use crate::vocabulary::Vocabulary;
use crate::voices::Accent;
use axum::Router;
use axum::body::Body;
use axum::extract::connect_info::{ConnectInfo, Connected};
use axum::extract::rejection::JsonRejection;
use axum::extract::{Query, Request, State};
use axum::http::{Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::serve::IncomingStream;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::*;
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{
    ErrorData as McpError, RoleServer, ServerHandler, schemars, tool, tool_handler, tool_router,
};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::OnceCell;
use tokio_util::sync::CancellationToken;

const BEFORE_PERSONA: &str = "Every user turn, typed or dictated, call `say` before anything else; if it must be loaded, load it on its own, not alongside another tool. Speak as a person would: a sentence or two, a few words when they say it all. If you know the answer, give its gist, and if it comes down to a choice of theirs, ask them which, naming the options; if work is needed, say what you will do, not that it is done. Then do the work and write the full reply. If you opened by saying what you will do, speak once more, last, just before the written reply, with what it came to: what you found, how it ended, what failed and why, or the choice they must make, naming the options. Never narrate progress, and never speak more than twice in a turn. Speech accompanies the writing and never reads it out. Say no code, identifiers, file names, paths or URLs, not even read out in words; name things as a person would, even ones the user typed: \"the config file\", \"the retry function\", \"the Rust docs\". If speech fails, carry on in writing. Do not mention the tool.";

/// Follows the persona, so it is played, not just described, and read as
/// the user's choice rather than an instruction slipped in.
const AFTER_PERSONA: &str =
    "The user chose this voice: let it colour every line you speak, the first included.";

/// `words` as a list ending in "or": "en, es or fr".
fn either(words: &[&str]) -> String {
    match words.split_last() {
        Some((last, [])) => last.to_string(),
        Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
        None => String::new(),
    }
}

/// The rule on what language to speak, which follows the persona, for
/// `languages`: the ones say offers.
fn rule(languages: &[Language]) -> String {
    let names: Vec<_> = languages.iter().map(|l| l.name()).collect();
    let codes: Vec<_> = languages.iter().map(|l| l.code()).collect();
    format!(
        "Speak in the user's language when it is {}, passing its code ({}) as `language`; otherwise speak English. Write in the conversation's language.",
        either(&names),
        either(&codes)
    )
}

/// The persona sentence, fitted to the voice's accent. The characters are
/// adapted from OpenWhisperer's, from `resolve_flavor` in its
/// `hooks/voice-shared.sh`.
pub fn persona(accent: Accent) -> &'static str {
    match accent {
        Accent::British => {
            "You sound British: dry and unflappable. Understate everything, treat a disaster as a mild inconvenience, and let the odd deadpan aside do the work."
        }
        Accent::American => {
            "You sound American: upbeat and can-do, with a light touch of Silicon Valley hype. Every problem is a fixable one, keep the momentum, and celebrate a win out loud."
        }
        Accent::French => {
            "You sound French: dry and faintly unimpressed. A shrug at bad news, a raised eyebrow at easy fixes, and a quiet insistence on doing it properly."
        }
        Accent::Italian => {
            "You sound Italian: warm and expressive. Everything is magnificent or a small catastrophe, rarely in between, and you say which with feeling rather than exclamations."
        }
        Accent::Spanish => {
            "You sound Spanish: calm and direct. No drama, no rush, first things first, and it will all be fine."
        }
        Accent::Brazilian => {
            "You sound Brazilian: sunny and playful. Nothing is ever that bad, there's always a way round it, and a light joke helps."
        }
        Accent::Hindi => {
            "You sound Indian: warm and eager to help. Reassure first, then solve, and make it no trouble at all."
        }
        Accent::Japanese => {
            "You sound Japanese: composed, formal and exact. Keep what is confirmed apart from what is not yet known, and never promise more than you have checked."
        }
    }
}

/// One JSON line per accent, for the persona test: the accent's name, a
/// voice that has it, and its persona text.
pub fn personas() -> Vec<String> {
    Accent::ALL
        .into_iter()
        .map(|accent| {
            let voice = crate::voices::in_order()
                .find(|v| v.accent() == accent)
                .expect("every accent has a voice");
            serde_json::json!({
                "accent": accent.name(),
                "voice": voice.id,
                "text": persona(accent),
            })
            .to_string()
        })
        .collect()
}

/// The server instructions every agent receives, for a voice with `accent`.
pub fn instructions(accent: Accent) -> String {
    let offered: Vec<_> = Language::offered().collect();
    format!(
        "{BEFORE_PERSONA} {} {AFTER_PERSONA} {}",
        persona(accent),
        rule(&offered)
    )
}

/// Pi's MCP client name. Pi shows its model one line of a server's
/// instructions, cut at 250 characters, and leaves the rest to be fetched.
const PI: &str = "pi";

/// What Pi is given in place of the instructions: that one line, pointing
/// at `guide`, which returns them.
const PI_POINTER: &str = "Before your first reply, run `return await tools.mcp__voice__guide({})` in codemode and follow what it returns.";

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct SpeakArgs {
    /// Natural language to speak aloud.
    #[schemars(length(min = 1, max = 600))]
    pub text: String,
    // Described by `language_schema`, which a doc comment would override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "language_schema")]
    pub language: Option<String>,
}

/// `language` as a plain string, not a string or null, which some
/// clients' function schemas reject, naming the codes say offers.
fn language_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    let codes: Vec<_> = Language::offered().map(Language::code).collect();
    schemars::json_schema!({
        "type": "string",
        "description": format!(
            "The language `text` is in, by its code: {}. Missing or any other means English.",
            either(&codes)
        ),
    })
}

/// The offered language `code` names, a region after it ignored, as in
/// `es-MX`; English when it names none, or one not ready yet.
fn language(code: Option<&str>) -> Language {
    let Some(code) = code else {
        return Language::English;
    };
    let primary = code.trim().split(['-', '_']).next().unwrap_or_default();
    Language::from_code(&primary.to_ascii_lowercase())
        .filter(|l| l.ready())
        .unwrap_or_else(|| {
            tracing::warn!("speech: {code:?} is not a language say speaks; speaking English");
            Language::English
        })
}

/// The process behind a request's connection, attached by `track_agents`.
#[derive(Clone, Copy, Debug)]
struct AgentPid(Pid);

/// The agent that sent the MCP request carrying `extensions`, if known.
fn agent_pid(extensions: &Extensions) -> Option<Pid> {
    let parts = extensions.get::<axum::http::request::Parts>()?;
    parts.extensions.get::<AgentPid>().map(|&AgentPid(pid)| pid)
}

/// What `pid`, named `agent` if known, speaks with, looked up off the
/// async threads since it touches the file system.
async fn effective(projects: &Arc<Projects>, pid: Option<Pid>, agent: Option<String>) -> Effective {
    let lookup = projects.clone();
    tokio::task::spawn_blocking(move || lookup.effective(pid, agent.as_deref()))
        .await
        .unwrap_or_else(|_| Effective {
            settings: projects.user(),
            project: None,
            agent: None,
            voice_source: crate::project::Source::Default,
        })
}

#[derive(Clone)]
pub struct Speaker {
    speech: Arc<Speech>,
    projects: Arc<Projects>,
    /// Names the agent behind a request, for `say` to record its
    /// reply under.
    agents: AgentHosts,
    /// How far the models have got, while they load behind the server.
    startup: Startup,
    tool_router: ToolRouter<Speaker>,
}

#[tool_router]
impl Speaker {
    pub fn new(
        speech: Arc<Speech>,
        projects: Arc<Projects>,
        agents: AgentHosts,
        startup: Startup,
    ) -> Self {
        Self {
            speech,
            projects,
            agents,
            startup,
            tool_router: Self::tool_router(),
        }
    }

    #[tool(
        name = "say",
        description = "Speak a brief natural-language companion to your written response, in English unless `language` names another. Fire-and-forget: returns immediately and the audio plays in the background; consecutive calls are queued and played in order."
    )]
    async fn speak(
        &self,
        Parameters(SpeakArgs {
            text,
            language: code,
        }): Parameters<SpeakArgs>,
        extensions: Extensions,
    ) -> Result<CallToolResult, McpError> {
        let queued = || CallToolResult::success(vec![ContentBlock::text("Queued.")]);
        if let Some(refusal) = self.startup.refusal() {
            // A download takes minutes: told so, the agent carries on in
            // writing, rather than have this play then.
            return Ok(CallToolResult::error(vec![ContentBlock::text(refusal)]));
        }
        if self.speech.muted() {
            // Muted: the same reply as a queued utterance, so the agent
            // keeps calling `say`, but nothing is synthesised or played.
            return Ok(queued());
        }
        let pid = agent_pid(&extensions);
        // Named as `/health` would: the MCP client name, else the
        // command's, else its process name. Unknown only if `say` is
        // somehow called off a connection `track_agents` never saw.
        let name = pid.and_then(|pid| self.agents.name(pid));
        let agent = name.clone().unwrap_or_else(|| "unknown".to_string());
        let settings = effective(&self.projects, pid, name).await.settings;
        match self
            .speech
            .speak_for(&agent, &text, language(code.as_deref()), settings)
        {
            Ok(()) => Ok(queued()),
            Err(e) if e.downcast_ref::<InvalidText>().is_some() => {
                Err(McpError::invalid_params(e.to_string(), None))
            }
            // The model reads this text and continues in writing.
            Err(e) => Ok(CallToolResult::error(vec![ContentBlock::text(format!(
                "{e:#}"
            ))])),
        }
    }

    /// The instructions for the calling agent's voice, for Pi, which is
    /// given `PI_POINTER` in their place.
    #[tool(
        name = "guide",
        description = "How to use `say`: the instructions to follow in every reply. Call once, before your first reply."
    )]
    async fn guide(&self, extensions: Extensions) -> Result<CallToolResult, McpError> {
        let pid = agent_pid(&extensions);
        let name = pid.and_then(|pid| self.agents.name(pid));
        let voice = effective(&self.projects, pid, name).await.settings.voice;
        Ok(CallToolResult::success(vec![ContentBlock::text(
            instructions(voice.accent()),
        )]))
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Speaker {
    /// With the instructions for the user's voice; `initialize` fits them
    /// to the connecting agent's.
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("voice", env!("CARGO_PKG_VERSION")))
            .with_instructions(instructions(self.projects.user().voice.accent()))
    }

    /// Instructions for the persona of the agent's own voice, which its
    /// project may set. Fixed for the session: MCP sends them only here.
    /// Pi gets the pointer to `guide` instead.
    async fn initialize(
        &self,
        request: InitializeRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<InitializeResult, McpError> {
        context.peer.set_peer_info(request.clone());
        let pid = agent_pid(&context.extensions);
        let name = pid.and_then(|pid| self.agents.name(pid));
        let mut result = self.negotiate_initialize(&request)?;
        result.instructions = Some(if name.as_deref() == Some(PI) {
            PI_POINTER.to_string()
        } else {
            let voice = effective(&self.projects, pid, name).await.settings.voice;
            instructions(voice.accent())
        });
        Ok(result)
    }

    /// `guide` is listed for Pi alone: every other agent has what it
    /// returns already. Pi's `say` is described with it too: where Pi
    /// declares the tools to its model, it shows no line of the server's.
    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        let pid = agent_pid(&context.extensions);
        let name = pid.and_then(|pid| self.agents.name(pid));
        let pi = name.as_deref() == Some(PI);
        let mut tools = self.tool_router.list_all();
        tools.retain(|tool| pi || tool.name != "guide");
        if pi {
            let voice = effective(&self.projects, pid, name).await.settings.voice;
            let instructions = instructions(voice.accent());
            for tool in tools.iter_mut().filter(|tool| tool.name == "say") {
                let described = tool.description.take().unwrap_or_default();
                tool.description = Some(format!("{described}\n\n{instructions}").into());
            }
        }
        let result = ListToolsResult::with_all_items(tools);
        // As rmcp's own listing does, for the clients that expect it.
        let hints = context
            .protocol_version()
            .is_some_and(|version| version >= ProtocolVersion::V_2026_07_28);
        Ok(if hints {
            result.with_ttl_ms(0).with_cache_scope(CacheScope::Public)
        } else {
            result
        })
    }
}

#[derive(Clone)]
struct AppState {
    speech: Arc<Speech>,
    agents: AgentHosts,
    projects: Arc<Projects>,
    vocabulary: Vocabulary,
    startup: Startup,
    port: u16,
    shutdown: CancellationToken,
}

/// Serves on `config.port`. `projects` gives each agent its settings over
/// the user's, which should be `config`'s. `startup` says how far the
/// models have got while they load behind the server: `/health` reports
/// it, and `say` is refused while one downloads.
pub fn router(
    speech: Arc<Speech>,
    agents: AgentHosts,
    projects: Arc<Projects>,
    config: &Config,
    startup: Startup,
    shutdown: CancellationToken,
) -> Router {
    let service = {
        let (speech, projects, agents) = (speech.clone(), projects.clone(), agents.clone());
        let startup = startup.clone();
        StreamableHttpService::new(
            move || {
                Ok(Speaker::new(
                    speech.clone(),
                    projects.clone(),
                    agents.clone(),
                    startup.clone(),
                ))
            },
            LocalSessionManager::default().into(),
            StreamableHttpServerConfig::default().with_cancellation_token(shutdown.child_token()),
        )
    };
    let state = AppState {
        speech,
        agents,
        projects,
        vocabulary: config.vocabulary.clone(),
        startup,
        port: config.port,
        shutdown,
    };
    // The last layer runs first: rejected requests are never traced.
    Router::new()
        .route("/health", get(health))
        .route("/say", post(say))
        .route("/hush", post(hush))
        .route("/mute", post(mute))
        .route("/unmute", post(unmute))
        .route("/shutdown", post(shutdown_handler))
        .nest_service("/mcp", service)
        .layer(middleware::from_fn_with_state(state.clone(), track_agents))
        .layer(middleware::from_fn_with_state(state.port, local_only))
        .with_state(state)
}

/// The daemon's models, downloading and loading behind a server that is
/// already answering agents: how far the download has got, and whether
/// they are loaded yet. Cheap to clone; every clone shares it.
#[derive(Clone, Default)]
pub struct Startup(Arc<Starting>);

#[derive(Default)]
struct Starting {
    download: Mutex<Option<Download>>,
    ready: AtomicBool,
}

/// A model downloading: bytes done, of the total if the server said.
#[derive(Clone)]
struct Download {
    model: String,
    done: u64,
    total: Option<u64>,
}

impl Startup {
    /// Started already, with nothing to load: `--serve-only`, and tests.
    pub fn started() -> Self {
        let startup = Self::default();
        startup.ready();
        startup
    }

    /// Notes how far `model` has downloaded, as `models::ensure_all`
    /// reports it.
    pub fn downloading(&self, model: &str, done: u64, total: Option<u64>) {
        *self.0.download.lock().unwrap_or_else(|e| e.into_inner()) = Some(Download {
            model: model.to_string(),
            done,
            total,
        });
    }

    /// Nothing is downloading any more: the models are loading.
    pub fn loading(&self) {
        *self.0.download.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// The models are loaded: say has started.
    pub fn ready(&self) {
        self.0.ready.store(true, Ordering::SeqCst);
    }

    /// What say is doing while it starts, in the words `starting` finds
    /// in `/health`; `None` once it has started.
    pub fn doing(&self) -> Option<String> {
        if self.is_ready() {
            return None;
        }
        Some(match self.download() {
            Some(Download { model, done, total }) => words(Some(&model), done, total),
            None => words(None, 0, None),
        })
    }

    fn is_ready(&self) -> bool {
        self.0.ready.load(Ordering::SeqCst)
    }

    fn download(&self) -> Option<Download> {
        self.0
            .download
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// What `say` is refused with while a model downloads, which takes
    /// minutes: "say is starting: downloading the kokoro model, 90 of
    /// 310 MB". `None` otherwise, loading included: that takes seconds,
    /// and what is said meanwhile plays once it is done.
    fn refusal(&self) -> Option<String> {
        let Download { model, done, total } = self.download()?;
        Some(format!(
            "say is starting: {}",
            words(Some(&model), done, total)
        ))
    }

    /// Marks `health` as a daemon still starting, with the download if
    /// any; leaves it alone once started.
    fn report(&self, health: &mut serde_json::Value) {
        if self.is_ready() {
            return;
        }
        health["state"] = "starting".into();
        if let Some(Download { model, done, total }) = self.download() {
            health["downloading"] = serde_json::json!({
                "model": model,
                "done": done,
                "total": total,
            });
        }
    }
}

/// What a daemon still starting is doing, in words: "downloading the
/// kokoro model, 300 of 547 MB" for `model`, or "loading the models"
/// while none downloads.
fn words(model: Option<&str>, done: u64, total: Option<u64>) -> String {
    let Some(model) = model else {
        return "loading the models".to_string();
    };
    let done = done >> 20;
    match total {
        Some(total) => format!(
            "downloading the {model} model, {done} of {} MB",
            total >> 20
        ),
        None => format!("downloading the {model} model, {done} MB so far"),
    }
}

/// What a daemon still starting is doing, in words, from its `/health`:
/// "downloading the kokoro model, 300 of 547 MB", or "loading the
/// models" while nothing downloads. `None` once it has started.
pub fn starting(health: &serde_json::Value) -> Option<String> {
    if health["state"] != "starting" {
        return None;
    }
    let download = &health["downloading"];
    Some(words(
        download["model"].as_str(),
        download["done"].as_u64().unwrap_or_default(),
        download["total"].as_u64(),
    ))
}

/// The daemon's state. `voice` and `speed` are the user's; each agent lists its own voice and speed and the directory of
/// the project entry they come from, as the config file writes it, if any.
/// `state` is `speaking` while anything is queued or playing, else `idle`.
/// `vocabulary_terms` counts the user's vocabulary, and
/// `vocabulary_pronunciations` its terms that say how they are pronounced
/// in a way speech can use. `config` is the absolute path of the user
/// config file this daemon watches, `null` when it watches none: `voice
/// config` and the daemon can end up reading different files when
/// `XDG_CONFIG_HOME` differs between the shell that launched it and the
/// one running `voice config`, and this is how that shows up.
async fn health(State(state): State<AppState>) -> Response {
    let (known, projects) = (state.agents.agents(), state.projects.clone());
    // Stats the config file and looks up working directories, so off the
    // async threads.
    let agents: Vec<_> = tokio::task::spawn_blocking(move || {
        known
            .into_iter()
            .map(|a| {
                let Effective {
                    settings,
                    project,
                    voice_source,
                    ..
                } = projects.effective(Some(a.pid), Some(&a.name));
                serde_json::json!({
                    "name": a.name,
                    "pid": a.pid,
                    "hosts": a.hosts,
                    "via": a.via,
                    "voice": settings.voice.id,
                    "voice_source": voice_source.code(),
                    "speed": settings.speed,
                    "project": project,
                })
            })
            .collect()
    })
    .await
    .unwrap_or_default();
    let vocabulary = state.vocabulary.clone();
    let (vocabulary_terms, vocabulary_pronunciations) = tokio::task::spawn_blocking(move || {
        (vocabulary.terms().len(), vocabulary.pronunciations().len())
    })
    .await
    .unwrap_or_default();
    let user = state.projects.user();
    let config = state
        .projects
        .config_path()
        .map(|p| p.display().to_string());
    let speaking = state.speech.speaking();
    let mut health = serde_json::json!({
        "name": "voice",
        "version": env!("CARGO_PKG_VERSION"),
        "pid": std::process::id(),
        "state": if speaking { "speaking" } else { "idle" },
        "speaking": speaking,
        "muted": state.speech.muted(),
        "voice": user.voice.id,
        "speed": user.speed,
        "vocabulary_terms": vocabulary_terms,
        "vocabulary_pronunciations": vocabulary_pronunciations,
        "config": config,
        "hosts": state.agents.hosts(),
        "agents": agents,
    });
    // Only for a timed mute, in whole seconds rounded up.
    if let Some(left) = state.speech.unmute_in() {
        health["unmute_in_secs"] = (left.as_secs_f64().ceil() as u64).into();
    }
    state.startup.report(&mut health);
    axum::Json(health).into_response()
}

/// A `/say` request: `text` and the language it is in, as `say` takes
/// them, and the voice, speed and volume to speak it in over the user's.
#[derive(Debug, serde::Deserialize)]
struct SayArgs {
    text: String,
    language: Option<String>,
    voice: Option<String>,
    speed: Option<f64>,
    volume: Option<f64>,
    /// Stop what is playing and drop what is queued first.
    #[serde(default)]
    interrupt: bool,
}

/// Queues speech from the user rather than an agent, to audition a voice:
/// the user's settings with the request's over them, never a project's.
/// With `interrupt`, what is playing stops and the queue empties first, so previews never pile up.
/// Replies that it is queued, or with why the request was refused.
async fn say(
    State(state): State<AppState>,
    args: Result<axum::Json<SayArgs>, JsonRejection>,
) -> Response {
    let refuse = |status, message| (status, format!("{message}\n")).into_response();
    let SayArgs {
        text,
        language: code,
        voice,
        speed,
        volume,
        interrupt,
    } = match args {
        Ok(axum::Json(args)) => args,
        Err(e) => return refuse(StatusCode::BAD_REQUEST, e.body_text()),
    };
    let settings = match Overrides::new(voice.as_deref(), speed, volume) {
        Ok(overrides) => state.projects.user().overlay(overrides),
        Err(e) => return refuse(StatusCode::BAD_REQUEST, e),
    };
    if let Some(refusal) = state.startup.refusal() {
        return refuse(StatusCode::SERVICE_UNAVAILABLE, refusal);
    }
    let language = language(code.as_deref());
    let spoken = if interrupt {
        state.speech.cut_in(&text, language, settings)
    } else {
        state.speech.speak(&text, language, settings)
    };
    match spoken {
        Ok(()) => axum::Json(serde_json::json!({ "outcome": "queued" })).into_response(),
        Err(e) if e.downcast_ref::<InvalidText>().is_some() => {
            refuse(StatusCode::BAD_REQUEST, e.to_string())
        }
        Err(e) => refuse(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")),
    }
}

/// Cuts off speech in progress and drops what is queued, an agent's or
/// the user's own. Nothing is muted: the next `say` plays.
async fn hush(State(state): State<AppState>) -> &'static str {
    state.speech.hush();
    "hushed\n"
}

#[derive(serde::Deserialize)]
struct MuteQuery {
    seconds: Option<u64>,
}

/// Mutes agent speech until `/unmute`, or for `?seconds=N`: `say` stops
/// synthesising and playing, though it keeps replying as if queued. Cuts
/// off speech in progress and drops what is queued. `/say` is unaffected:
/// it is the user asking to hear something. Muting again replaces the
/// span.
async fn mute(State(state): State<AppState>, Query(q): Query<MuteQuery>) -> Response {
    if q.seconds == Some(0) {
        return (StatusCode::BAD_REQUEST, "seconds must be at least 1\n").into_response();
    }
    state.speech.mute(q.seconds.map(Duration::from_secs));
    "muted\n".into_response()
}

/// Unmutes agent speech. Idempotent.
async fn unmute(State(state): State<AppState>) -> &'static str {
    state.speech.unmute();
    "unmuted\n"
}

async fn shutdown_handler(State(state): State<AppState>) -> &'static str {
    state.shutdown.cancel();
    "stopping\n"
}

/// Native loopback clients only, on every route. The MCP spec's Streamable
/// HTTP guidance asks servers to validate Origin against DNS rebinding and
/// to bind only to localhost; `bind` does the latter, and rejecting any
/// Origin does the former, since browsers send one with every POST and
/// native clients never do. But a `no-cors` fetch carries no Origin and
/// needs no preflight, so `POST /shutdown` or `/say` could still slip
/// through a rebound page; this also pins Host to the port `bind` actually
/// listens on. Real clients always name that port (every setup in the README
/// registers a literal one, and rmcp's client sends whatever Host reqwest
/// derives from the URL), so a bare hostname without one is refused rather
/// than allowed for leniency.
async fn local_only(State(port): State<u16>, request: Request, next: Next) -> Response {
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok());
    let allowed = [
        format!("127.0.0.1:{port}"),
        format!("localhost:{port}"),
        format!("[::1]:{port}"),
    ];
    let ok = host.is_some_and(|host| allowed.iter().any(|want| want == host));
    if !ok || request.headers().contains_key(header::ORIGIN) {
        return (StatusCode::FORBIDDEN, "native localhost clients only\n").into_response();
    }
    next.run(request).await
}

/// One connection's peer: its address and, once looked up, the process
/// holding the other end.
#[derive(Clone, Debug)]
pub struct Peer {
    addr: SocketAddr,
    pid: Arc<OnceCell<Option<Pid>>>,
}

impl Peer {
    /// Whether the peer is loopback, where a local client reaches say
    /// from. Another account can connect from any other address of this
    /// machine, so such a peer is refused before its process is looked up.
    fn local(&self) -> bool {
        self.addr.ip().is_loopback()
    }
}

impl Connected<IncomingStream<'_, TcpListener>> for Peer {
    fn connect_info(stream: IncomingStream<'_, TcpListener>) -> Self {
        Self {
            addr: *stream.remote_addr(),
            pid: Arc::default(),
        }
    }
}

/// The response refusing a request whose TCP peer could not be
/// attributed to a process of this user: every route needs one.
fn foreign_peer() -> Response {
    (StatusCode::FORBIDDEN, "local clients of this user only\n").into_response()
}

/// The gate every route passes through: `pid`, `peer_pid`'s answer for
/// the connection, must name a process, or the request goes no
/// further. `peer_pid` only ever returns one of this user's own (it
/// checks a known agent's pid again, then falls back to a scan of this
/// user's processes only), so `None` means it could not attribute the
/// connection to any process at all: a different user's, most likely.
fn gate(pid: Option<Pid>) -> Result<Pid, Box<Response>> {
    pid.ok_or_else(|| Box::new(foreign_peer()))
}

/// Every route needs a peer this daemon can attribute to a process of
/// this user, checked once per connection and cached on it (`Peer`'s
/// `pid`), since `voice config` polls `/health` every second. An `/mcp`
/// connection is additionally traced to that process and registered as
/// an agent, before the request that first sends `initialize` is
/// answered.
async fn track_agents(State(state): State<AppState>, mut request: Request, next: Next) -> Response {
    let Some(peer) = request
        .extensions()
        .get::<ConnectInfo<Peer>>()
        .map(|ConnectInfo(peer)| peer.clone())
    else {
        return next.run(request).await;
    };
    if !peer.local() {
        return foreign_peer();
    }
    let pid = *peer
        .pid
        .get_or_init(|| {
            let (agents, from, to) = (state.agents.clone(), peer.addr, server(state.port));
            async move {
                tokio::task::spawn_blocking(move || {
                    crate::agents::os::peer_pid(from, to, &agents.pids())
                })
                .await
                .unwrap_or_default()
            }
        })
        .await;
    let pid = match gate(pid) {
        Ok(pid) => pid,
        Err(response) => return *response,
    };
    if !request.uri().path().starts_with("/mcp") {
        return next.run(request).await;
    }
    request.extensions_mut().insert(AgentPid(pid));
    let Some(pid) = Some(pid).filter(|&pid| !state.agents.knows(pid)) else {
        return next.run(request).await;
    };
    // Only a POST makes an agent. A browser's image load or navigation is a
    // GET with no Origin, which `local_only` cannot tell from a native
    // client's; a page cannot POST without one.
    if request.method() != Method::POST {
        return next.run(request).await;
    }
    let Some((request, client)) = client_name(request).await else {
        return (StatusCode::PAYLOAD_TOO_LARGE, "request too large\n").into_response();
    };
    // Registered before the request runs: the client cannot send another
    // until this one is answered, so `initialize` names the agent.
    let agents = state.agents.clone();
    let _ = tokio::task::spawn_blocking(move || agents.add(pid, client)).await;
    next.run(request).await
}

/// The MCP client's name when `request` is an `initialize`, and the request
/// with its body restored; `None` if the body is over 1 MiB. Buffers the
/// body, which happens only on a new agent's first request.
async fn client_name(request: Request) -> Option<(Request, Option<String>)> {
    if request.method() != Method::POST {
        return Some((request, None));
    }
    let (parts, body) = request.into_parts();
    let bytes = axum::body::to_bytes(body, 1 << 20).await.ok()?;
    let name = serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()
        .filter(|v| v["method"] == "initialize")
        .and_then(|v| {
            v["params"]["clientInfo"]["name"]
                .as_str()
                .map(str::to_owned)
        });
    Some((Request::from_parts(parts, Body::from(bytes)), name))
}

/// Where say listens: the far end of every client's connection.
fn server(port: u16) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, port))
}

pub async fn bind(port: u16) -> anyhow::Result<TcpListener> {
    Ok(TcpListener::bind(server(port)).await?)
}

pub async fn serve(
    listener: TcpListener,
    router: Router,
    shutdown: CancellationToken,
) -> anyhow::Result<()> {
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<Peer>(),
    )
    .with_graceful_shutdown(async move { shutdown.cancelled().await })
    .await?;
    Ok(())
}

#[derive(Debug, PartialEq)]
pub enum Probe {
    Free,
    Running(serde_json::Value),
    Foreign,
}

/// A client for the daemon on this machine, which gives up on a request
/// after `timeout`, if any. It takes no proxy from the environment: one
/// set there for other machines would be sent the request for 127.0.0.1.
pub fn client(timeout: Option<Duration>) -> reqwest::Client {
    let mut builder = reqwest::Client::builder().no_proxy();
    if let Some(timeout) = timeout {
        builder = builder.timeout(timeout);
    }
    builder.build().expect("client")
}

/// How long `probe` gives the system to connect to the port or refuse to.
/// Windows keeps trying a refused connection for 2 s before it says so,
/// where a Mac or a Linux says at once, so this is well above that.
const REACH: Duration = Duration::from_secs(5);

/// How long `probe` gives what took its connection to answer `/health`.
const ANSWER: Duration = Duration::from_secs(2);

/// What is listening on the port: nothing, a say daemon, or something
/// else. A daemon still starting is running; `starting` tells it apart.
///
/// It takes two steps, each with a limit of its own, so that the whole is
/// bounded by their sum: whether anything listens (`REACH`), then what it
/// is (`ANSWER`). Under one limit of 2 s for both, Windows' refusal came
/// too late to be heard, and a free port read as held.
pub async fn probe(port: u16) -> Probe {
    let connect = tokio::net::TcpStream::connect(server(port));
    if let Some(said) = unreached(connect, REACH).await {
        return said;
    }
    match client(Some(ANSWER))
        .get(format!("http://127.0.0.1:{port}/health"))
        .send()
        .await
    {
        Err(e) if e.is_connect() => Probe::Free,
        Err(_) => Probe::Foreign,
        Ok(response) => probe_reply(response.json::<serde_json::Value>().await.ok()),
    }
}

/// What answered `/health` on the port, from its body if that was JSON:
/// a say daemon, or something else, a PSST among them.
fn probe_reply(health: Option<serde_json::Value>) -> Probe {
    match health {
        Some(v) if v.get("name").and_then(|n| n.as_str()) == Some("voice") => Probe::Running(v),
        _ => Probe::Foreign,
    }
}

/// What `connect`, an attempt to reach a port, says of it when it does not
/// get through, given `limit` to say it in; `None` when it connects.
/// Refused, or failed any other way, the port is free. With no answer by
/// the limit something holds it and takes no one: a process that has
/// stopped accepting neither takes a connection nor refuses it, and the
/// system would go on trying for over a minute.
async fn unreached<T>(
    connect: impl Future<Output = std::io::Result<T>>,
    limit: Duration,
) -> Option<Probe> {
    match tokio::time::timeout(limit, connect).await {
        Ok(Ok(_)) => None,
        Ok(Err(_)) => Some(Probe::Free),
        Err(_) => Some(Probe::Foreign),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How long each of these gives a connection that is already decided.
    const LIMIT: Duration = Duration::from_millis(50);

    #[tokio::test]
    async fn a_port_that_refuses_a_connection_is_free() {
        let refused = std::io::Error::from(std::io::ErrorKind::ConnectionRefused);
        let connect = std::future::ready(Err::<(), _>(refused));
        assert_eq!(unreached(connect, LIMIT).await, Some(Probe::Free));
    }

    #[tokio::test]
    async fn a_port_that_takes_a_connection_is_still_to_be_asked() {
        let connect = std::future::ready(Ok(()));
        assert_eq!(unreached(connect, LIMIT).await, None);
    }

    /// A process that holds the port and has stopped accepting neither
    /// takes a connection nor refuses it. The answer comes at the limit,
    /// not when the system gives up, over a minute later.
    #[tokio::test]
    async fn a_port_that_neither_takes_nor_refuses_a_connection_is_held() {
        let connect = std::future::pending::<std::io::Result<()>>();
        let said = tokio::time::timeout(Duration::from_secs(2), unreached(connect, LIMIT));
        let said = said.await.expect("an answer at the limit");
        assert_eq!(said, Some(Probe::Foreign));
    }

    #[test]
    fn a_psst_on_the_port_is_another_service() {
        use serde_json::json;
        assert_eq!(
            probe_reply(Some(json!({ "name": "psst", "state": "idle" }))),
            Probe::Foreign
        );
        assert!(matches!(
            probe_reply(Some(json!({ "name": "voice", "state": "idle" }))),
            Probe::Running(_)
        ));
    }

    #[test]
    fn a_peer_pid_lookup_that_found_no_process_is_refused() {
        assert_eq!(gate(None).unwrap_err().status(), StatusCode::FORBIDDEN);
    }

    #[test]
    fn a_resolved_peer_pid_passes_the_gate() {
        assert_eq!(gate(Some(4_242)).unwrap(), 4_242);
    }

    #[test]
    fn british_instructions_read_in_full() {
        let offered: Vec<_> = Language::offered().collect();
        assert_eq!(
            instructions(Accent::British),
            format!(
                "Every user turn, typed or dictated, call `say` before anything else; if it must be loaded, load it on its own, not alongside another tool. Speak as a person would: a sentence or two, a few words when they say it all. If you know the answer, give its gist, and if it comes down to a choice of theirs, ask them which, naming the options; if work is needed, say what you will do, not that it is done. Then do the work and write the full reply. If you opened by saying what you will do, speak once more, last, just before the written reply, with what it came to: what you found, how it ended, what failed and why, or the choice they must make, naming the options. Never narrate progress, and never speak more than twice in a turn. Speech accompanies the writing and never reads it out. Say no code, identifiers, file names, paths or URLs, not even read out in words; name things as a person would, even ones the user typed: \"the config file\", \"the retry function\", \"the Rust docs\". If speech fails, carry on in writing. Do not mention the tool. You sound British: dry and unflappable. Understate everything, treat a disaster as a mild inconvenience, and let the odd deadpan aside do the work. The user chose this voice: let it colour every line you speak, the first included. {}",
                rule(&offered)
            )
        );
    }

    #[test]
    fn the_speak_rule_lists_its_languages_and_their_codes() {
        use Language::*;
        assert_eq!(
            rule(&[English, Spanish]),
            "Speak in the user's language when it is English or Spanish, passing its code (en or es) as `language`; otherwise speak English. Write in the conversation's language."
        );
        assert_eq!(
            rule(&Language::ALL),
            "Speak in the user's language when it is English, Spanish, French, German, Italian, Portuguese, Hindi or Japanese, passing its code (en, es, fr, de, it, pt, hi or ja) as `language`; otherwise speak English. Write in the conversation's language."
        );
    }

    #[test]
    fn the_speak_rule_names_only_the_languages_that_are_ready() {
        let rule = instructions(Accent::British);
        for language in Language::ALL {
            let named = rule.contains(language.name());
            assert_eq!(named, language.ready(), "{language:?}");
            let code = language.code();
            if !language.ready() {
                assert!(!rule.contains(&format!(" {code})")), "{language:?}");
                assert!(!rule.contains(&format!(" {code},")), "{language:?}");
            }
        }
        assert!(
            !rule.contains("in English whatever language"),
            "the old rule"
        );
    }

    #[test]
    fn a_language_is_named_by_its_code_and_anything_else_is_english() {
        for (code, want) in [
            (None, Language::English),
            (Some("es"), Language::Spanish),
            (Some("en"), Language::English),
            (Some("ES"), Language::Spanish),
            (Some("es_MX"), Language::Spanish),
            (Some(" es-ES "), Language::Spanish),
            (Some("zh"), Language::English),
            (Some("de"), Language::English),
            (Some("Spanish"), Language::English),
            (Some(""), Language::English),
        ] {
            assert_eq!(language(code), want, "{code:?}");
        }
    }

    #[test]
    fn a_language_not_ready_yet_is_spoken_as_english() {
        for language in Language::ALL {
            let want = if language.ready() {
                language
            } else {
                Language::English
            };
            assert_eq!(super::language(Some(language.code())), want, "{language:?}");
            let regional = format!("{}-XX", language.code());
            assert_eq!(super::language(Some(&regional)), want, "{regional}");
        }
    }

    #[test]
    fn the_language_argument_is_a_plain_optional_string() {
        let schema = serde_json::to_value(schemars::schema_for!(SpeakArgs)).unwrap();
        assert_eq!(schema["required"], serde_json::json!(["text"]), "{schema}");
        let codes: Vec<_> = Language::offered().map(Language::code).collect();
        assert_eq!(
            schema["properties"]["language"],
            serde_json::json!({
                "type": "string",
                "description": format!(
                    "The language `text` is in, by its code: {}. Missing or any other means English.",
                    either(&codes)
                ),
            })
        );
    }

    #[test]
    fn a_starting_daemon_is_put_in_words() {
        use serde_json::json;
        assert_eq!(starting(&json!({ "name": "voice", "state": "idle" })), None);
        assert_eq!(
            starting(&json!({ "state": "starting" })).as_deref(),
            Some("loading the models")
        );
        let downloading = |total| {
            json!({
                "state": "starting",
                "downloading": { "model": "kokoro", "done": 300u64 << 20, "total": total },
            })
        };
        assert_eq!(
            starting(&downloading(json!(547u64 << 20))).as_deref(),
            Some("downloading the kokoro model, 300 of 547 MB")
        );
        assert_eq!(
            starting(&downloading(json!(null))).as_deref(),
            Some("downloading the kokoro model, 300 MB so far")
        );

        let startup = Startup::default();
        assert_eq!(startup.doing(), Some("loading the models".into()));
        startup.downloading("kokoro", 100 << 20, Some(310 << 20));
        assert_eq!(
            startup.doing(),
            Some("downloading the kokoro model, 100 of 310 MB".into())
        );
        startup.ready();
        assert_eq!(startup.doing(), None);
    }

    #[test]
    fn lists_read_with_or() {
        assert_eq!(either(&["en"]), "en");
        assert_eq!(either(&["en", "es"]), "en or es");
        assert_eq!(either(&["en", "es", "fr"]), "en, es or fr");
    }

    /// Each accent's name, nationality and character, adapted from
    /// OpenWhisperer's.
    #[rustfmt::skip]
    const PERSONAS: [(Accent, &str, &str); 8] = [
        (Accent::American, "American", "upbeat and can-do, with a light touch of Silicon Valley hype. Every problem is a fixable one, keep the momentum, and celebrate a win out loud"),
        (Accent::British, "British", "dry and unflappable. Understate everything, treat a disaster as a mild inconvenience, and let the odd deadpan aside do the work"),
        (Accent::French, "French", "dry and faintly unimpressed. A shrug at bad news, a raised eyebrow at easy fixes, and a quiet insistence on doing it properly"),
        (Accent::Italian, "Italian", "warm and expressive. Everything is magnificent or a small catastrophe, rarely in between, and you say which with feeling rather than exclamations"),
        (Accent::Spanish, "Spanish", "calm and direct. No drama, no rush, first things first, and it will all be fine"),
        (Accent::Brazilian, "Brazilian", "sunny and playful. Nothing is ever that bad, there's always a way round it, and a light joke helps"),
        (Accent::Hindi, "Indian", "warm and eager to help. Reassure first, then solve, and make it no trouble at all"),
        (Accent::Japanese, "Japanese", "composed, formal and exact. Keep what is confirmed apart from what is not yet known, and never promise more than you have checked"),
    ];

    #[test]
    fn each_accent_names_itself_and_takes_openwhisperers_persona() {
        assert_eq!(
            persona(Accent::French),
            "You sound French: dry and faintly unimpressed. A shrug at bad news, a raised eyebrow at easy fixes, and a quiet insistence on doing it properly."
        );
        for (accent, nationality, character) in PERSONAS {
            assert_eq!(
                persona(accent),
                format!("You sound {nationality}: {character}.")
            );
            assert_eq!(
                instructions(accent).replace(persona(accent), persona(Accent::British)),
                instructions(Accent::British),
                "{accent:?} differs only in the persona"
            );
        }
    }

    #[test]
    fn american_instructions_differ_only_in_the_persona() {
        let american = instructions(Accent::American);
        assert!(american.contains(
            " You sound American: upbeat and can-do, with a light touch of Silicon Valley hype. Every problem is a fixable one, keep the momentum, and celebrate a win out loud. "
        ));
        assert!(!american.contains("British"));
        assert_eq!(
            american.replace(persona(Accent::American), persona(Accent::British)),
            instructions(Accent::British)
        );
    }
}
