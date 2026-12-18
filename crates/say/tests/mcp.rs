use common::Feeds;
use common::level::Level;
use common::words::Words;
use rmcp::ServiceExt;
use rmcp::model::{
    CallToolRequestParams, ClientCapabilities, Implementation, InitializeRequestParams,
};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use say::agents::Pid;
use say::config::Config;
use say::engine::{NullOutput, Output, Pending, ToneTts, Tts};
use say::language::Language;
use say::mcp::{self, Probe};
use say::project::Projects;
use say::speech::Speech;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;
use tungstenite::{Error as WsError, Message};

async fn start() -> (u16, CancellationToken) {
    let (port, shutdown, _speech) = start_with(Arc::new(NullOutput::new())).await;
    (port, shutdown)
}

async fn start_with(output: Arc<dyn Output>) -> (u16, CancellationToken, Arc<Speech>) {
    start_configured(output, Config::default()).await
}

/// Serves `config` on a free port instead of `config.port`. No agent is
/// in a project.
async fn start_configured(
    output: Arc<dyn Output>,
    config: Config,
) -> (u16, CancellationToken, Arc<Speech>) {
    start_serving(output, Arc::new(ToneTts), config, |_| None).await
}

/// As `start_configured`, speaking through `tts` and taking `cwd` for
/// where each agent works.
async fn start_serving(
    output: Arc<dyn Output>,
    tts: Arc<dyn Tts>,
    config: Config,
    cwd: impl Fn(Pid) -> Option<PathBuf> + Send + Sync + 'static,
) -> (u16, CancellationToken, Arc<Speech>) {
    let projects = Projects::new(&config, None, cwd);
    serve_projects(output, tts, config, projects).await
}

/// Serves the user file at `file`, read again whenever it changes, as the
/// daemon does, speaking through `tts` and taking `cwd` for where each
/// agent works.
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
async fn start_watching(
    tts: Arc<dyn Tts>,
    file: &std::path::Path,
    cwd: impl Fn(Pid) -> Option<PathBuf> + Send + Sync + 'static,
) -> (u16, CancellationToken, Arc<Speech>) {
    let config = parsed(&std::fs::read_to_string(file).unwrap());
    let projects = Projects::new(&config, None, cwd).watching(file.to_path_buf());
    let output = Arc::new(NullOutput::new());
    serve_projects(output, tts, config, projects).await
}

/// Serves `config` on a free port with `projects` giving each agent its
/// settings.
async fn serve_projects(
    output: Arc<dyn Output>,
    tts: Arc<dyn Tts>,
    config: Config,
    projects: Projects,
) -> (u16, CancellationToken, Arc<Speech>) {
    let agents = say::agents::AgentHosts::default();
    serve_tracking(output, tts, config, projects, agents, Feeds::default()).await
}

/// Serves the default config on a free port with `agents` as its
/// registry, for a test to look into.
async fn serve_agents(agents: say::agents::AgentHosts) -> (u16, CancellationToken) {
    let config = Config::default();
    let projects = Projects::new(&config, None, |_| None);
    let output = Arc::new(NullOutput::new());
    let (port, shutdown, _speech) = serve_tracking(
        output,
        Arc::new(ToneTts),
        config,
        projects,
        agents,
        Feeds::default(),
    )
    .await;
    (port, shutdown)
}

/// Serves the default config on a free port with `feeds` as what is
/// heard and `agents` as the registry, for a test to note sound or words
/// in.
async fn serve_feeds(feeds: Feeds, agents: say::agents::AgentHosts) -> (u16, CancellationToken) {
    let config = Config::default();
    let projects = Projects::new(&config, None, |_| None);
    let output = Arc::new(NullOutput::new());
    let tts = Arc::new(ToneTts);
    let (port, shutdown, _speech) =
        serve_tracking(output, tts, config, projects, agents, feeds).await;
    (port, shutdown)
}

/// As `serve_feeds`, with `level` as what is heard.
async fn serve_level(level: Level) -> (u16, CancellationToken) {
    let feeds = Feeds {
        level,
        ..Feeds::default()
    };
    serve_feeds(feeds, say::agents::AgentHosts::default()).await
}

/// As `serve_feeds`, with `words` as what a dictation hears.
async fn serve_words(words: Words) -> (u16, CancellationToken) {
    let feeds = Feeds {
        words,
        ..Feeds::default()
    };
    serve_feeds(feeds, say::agents::AgentHosts::default()).await
}

/// As `serve_projects`, with `agents` as the registry and `feeds` as what
/// is heard.
async fn serve_tracking(
    output: Arc<dyn Output>,
    tts: Arc<dyn Tts>,
    config: Config,
    projects: Projects,
    agents: say::agents::AgentHosts,
    feeds: Feeds,
) -> (u16, CancellationToken, Arc<Speech>) {
    let listener = mcp::bind(0).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let config = Config { port, ..config };
    let speech = Arc::new(Speech::new(tts, output, 600, config.voice));
    let shutdown = CancellationToken::new();
    let projects = Arc::new(projects);
    let router = mcp::router(
        speech.clone(),
        agents,
        projects,
        &config,
        mcp::Startup::started(),
        feeds,
        shutdown.clone(),
    );
    tokio::spawn(mcp::serve(listener, router, shutdown.clone()));
    (port, shutdown, speech)
}

fn call(text: String) -> CallToolRequestParams {
    speak_with(serde_json::json!({ "text": text }))
}

/// A `say` call with `arguments`.
fn speak_with(arguments: serde_json::Value) -> CallToolRequestParams {
    serde_json::from_value(serde_json::json!({ "name": "say", "arguments": arguments })).unwrap()
}

#[tokio::test]
async fn speak_takes_the_language_its_text_is_in() {
    let tts = Arc::new(say::engine::RecordingTts::default());
    let (port, shutdown, speech) = start_serving(
        Arc::new(NullOutput::new()),
        tts.clone(),
        Config::default(),
        |_| None,
    )
    .await;
    let transport = StreamableHttpClientTransport::from_uri(format!("http://127.0.0.1:{port}/mcp"));
    let client = ().serve(transport).await.unwrap();

    for arguments in [
        serde_json::json!({ "text": "Hola, ya está.", "language": "es" }),
        serde_json::json!({ "text": "Right then." }),
        serde_json::json!({ "text": "Right then.", "language": null }),
        serde_json::json!({ "text": "Ni hao.", "language": "zh" }),
        serde_json::json!({ "text": "Listo.", "language": "es-MX" }),
    ] {
        let result = client.call_tool(speak_with(arguments.clone())).await;
        let result = result.unwrap_or_else(|e| panic!("{arguments}: {e}"));
        assert_eq!(result.content[0].as_text().unwrap().text, "Queued.");
    }
    wait_until_quiet(&speech).await;
    assert_eq!(
        tts.calls(),
        ["charles", "charles", "charles", "charles", "charles",],
        "the agent's own voice speaks every language"
    );
    assert_eq!(
        tts.languages(),
        [
            Language::Spanish,
            Language::English,
            Language::English,
            Language::English,
            Language::Spanish,
        ],
        "Japanese is not one say speaks"
    );
    let refused = client
        .call_tool(speak_with(
            serde_json::json!({ "text": "Hola.", "language": 3 }),
        ))
        .await
        .unwrap();
    assert_eq!(
        refused.is_error,
        Some(true),
        "a language is a string: {refused:?}"
    );
    wait_until_quiet(&speech).await;
    assert_eq!(tts.calls().len(), 5, "nothing more spoken");

    client.cancel().await.unwrap();
    shutdown.cancel();
}

#[tokio::test]
async fn speak_bounds_its_text_in_the_schema_not_the_prose() {
    let (port, shutdown) = start().await;
    let transport = StreamableHttpClientTransport::from_uri(format!("http://127.0.0.1:{port}/mcp"));
    let client = ().serve(transport).await.unwrap();

    let tools = client.list_all_tools().await.unwrap();
    let speak = tools.iter().find(|t| t.name == "say").unwrap();
    let schema = serde_json::Value::Object((*speak.input_schema).clone());
    let text = &schema["properties"]["text"];
    assert_eq!(text["minLength"], 1, "{text}");
    assert_eq!(text["maxLength"], 600, "{text}");
    let description = speak.description.as_deref().unwrap();
    assert!(!description.contains("600"), "{description}");
    assert!(
        !text["description"].as_str().unwrap().contains("600"),
        "{text}"
    );

    client.cancel().await.unwrap();
    shutdown.cancel();
}

#[tokio::test]
async fn speak_speaks_a_language_not_ready_yet_as_english() {
    let tts = Arc::new(say::engine::RecordingTts::default());
    let (port, shutdown, speech) = start_serving(
        Arc::new(NullOutput::new()),
        tts.clone(),
        Config::default(),
        |_| None,
    )
    .await;
    let transport = StreamableHttpClientTransport::from_uri(format!("http://127.0.0.1:{port}/mcp"));
    let client = ().serve(transport).await.unwrap();

    for language in Language::ALL {
        let arguments = serde_json::json!({ "text": "Hello.", "language": language.code() });
        client.call_tool(speak_with(arguments)).await.unwrap();
    }
    wait_until_quiet(&speech).await;
    let want: Vec<_> = Language::ALL
        .into_iter()
        .map(|l| if l.ready() { l } else { Language::English })
        .collect();
    assert_eq!(tts.languages(), want);
    for voice in tts.calls() {
        assert_eq!(
            voice, "charles",
            "the agent's own voice, whatever the language"
        );
    }

    client.cancel().await.unwrap();
    shutdown.cancel();
}

#[tokio::test]
async fn speak_offers_its_language_argument() {
    let (port, shutdown) = start().await;
    let transport = StreamableHttpClientTransport::from_uri(format!("http://127.0.0.1:{port}/mcp"));
    let client = ().serve(transport).await.unwrap();

    let tools = client.list_all_tools().await.unwrap();
    let speak = tools.iter().find(|t| t.name == "say").unwrap();
    assert!(
        speak.description.as_deref().unwrap().contains("`language`"),
        "{:?}",
        speak.description
    );
    let schema = serde_json::Value::Object((*speak.input_schema).clone());
    assert_eq!(schema["required"], serde_json::json!(["text"]), "{schema}");
    let language = &schema["properties"]["language"];
    let keys: Vec<_> = language.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["description", "type"], "{language}");
    assert_eq!(
        language["type"], "string",
        "not a string or null: {language}"
    );
    let described = language["description"].as_str().unwrap();
    let listed = described
        .split_once("by its code: ")
        .and_then(|(_, rest)| rest.split_once(". Missing"))
        .map(|(list, _)| list.replace(" or ", ", "))
        .unwrap_or_else(|| panic!("{described}"));
    let codes: Vec<_> = Language::offered().map(Language::code).collect();
    assert_eq!(listed, codes.join(", "), "only the ready ones: {described}");

    client.cancel().await.unwrap();
    shutdown.cancel();
}

#[tokio::test]
async fn initialize_lists_speak_and_instructions() {
    let (port, shutdown) = start().await;
    let transport = StreamableHttpClientTransport::from_uri(format!("http://127.0.0.1:{port}/mcp"));
    let client = ().serve(transport).await.unwrap();

    let info = client.peer_info().unwrap().clone();
    let instructions = info.instructions.as_ref().unwrap();
    assert_eq!(info.server_info.as_ref().unwrap().name, "callbox");
    assert!(instructions.contains("call `say` before anything else"));
    assert!(instructions.contains("never speak more than twice in a turn"));
    assert!(instructions.contains(mcp::PERSONA));
    assert!(instructions.contains("Do not mention the tool."));
    let tools = client.list_all_tools().await.unwrap();
    let say = tools.iter().find(|t| t.name == "say").unwrap();
    assert!(
        !say.description.as_deref().unwrap().contains(mcp::PERSONA),
        "it has the instructions already"
    );
    assert!(
        !tools.iter().any(|t| t.name == "guide"),
        "it has the instructions already"
    );

    let ok = client.call_tool(call("hello".into())).await.unwrap();
    assert_eq!(ok.content[0].as_text().unwrap().text, "Queued.");
    assert!(client.call_tool(call("x".repeat(601))).await.is_err());
    assert!(client.call_tool(call("   ".into())).await.is_err());

    client.cancel().await.unwrap();
    shutdown.cancel();
}

/// What an agent says, as it sent it, leaves its unusual terms for the
/// dictations that answer it; a `say` refused leaves none, nor does the
/// user's own `/say`, which no agent said.
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[tokio::test]
async fn what_an_agent_says_leaves_its_terms() {
    let feeds = Feeds::default();
    let spoken = feeds.spoken.clone();
    let (port, shutdown) = serve_feeds(feeds, say::agents::AgentHosts::default()).await;
    let transport = StreamableHttpClientTransport::from_uri(format!("http://127.0.0.1:{port}/mcp"));
    let client = ().serve(transport).await.unwrap();

    let ok = client
        .call_tool(call("I moved it to Hetzner, and the API is up.".into()))
        .await
        .unwrap();
    assert_eq!(ok.content[0].as_text().unwrap().text, "Queued.");
    assert_eq!(spoken.terms(), ["Hetzner", "API"]);
    let long = format!("the Zanzibar {}", "x".repeat(600));
    assert!(client.call_tool(call(long)).await.is_err());
    say(port, serde_json::json!({ "text": "ask Kokoro" })).await;
    assert_eq!(spoken.terms(), ["Hetzner", "API"]);

    client.cancel().await.unwrap();
    shutdown.cancel();
}

/// The character in the user file is what a session is told as it
/// starts; one written since reaches the next session, not this one.
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[tokio::test]
async fn a_new_session_is_told_the_character_in_the_file() {
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("config.toml");
    std::fs::write(&file, "[speech]\ncharacter = \"Calm, and brief.\"\n").unwrap();
    let tts = Arc::new(say::engine::RecordingTts::default());
    let (port, shutdown, _speech) = start_watching(tts, &file, |_| None).await;
    let connect = || async {
        let transport =
            StreamableHttpClientTransport::from_uri(format!("http://127.0.0.1:{port}/mcp"));
        ().serve(transport).await.unwrap()
    };

    let first = connect().await;
    let told = first.peer_info().unwrap().instructions.clone().unwrap();
    assert_eq!(told, mcp::instructions(Some("Calm, and brief.")));
    assert!(!told.contains(mcp::PERSONA), "{told}");

    std::fs::write(&file, "").unwrap();
    let second = connect().await;
    assert_eq!(
        second.peer_info().unwrap().instructions.as_deref(),
        Some(mcp::instructions(None).as_str())
    );

    first.cancel().await.unwrap();
    second.cancel().await.unwrap();
    shutdown.cancel();
}

/// The test process is the agent, named "pi" over the MCP handshake. Pi
/// shows its model one line of a server's instructions, so that line
/// points at `guide`, which returns what other agents are given outright.
#[cfg(any(target_os = "macos", windows))]
#[tokio::test]
async fn pi_is_pointed_at_a_guide_that_returns_the_instructions() {
    let (port, shutdown) = start().await;
    let transport = StreamableHttpClientTransport::from_uri(format!("http://127.0.0.1:{port}/mcp"));
    let client = client_named("pi").serve(transport).await.unwrap();

    let info = client.peer_info().unwrap().clone();
    let pointer = info.instructions.as_deref().unwrap();
    assert!(
        pointer.contains("`return await tools.mcp__callbox__guide({})`"),
        "a script without `return` shows the model nothing: {pointer}"
    );
    assert!(!pointer.contains('\n'), "Pi shows the first line");
    assert!(pointer.len() <= 250, "which it cuts at 250 characters");
    let tools = client.list_all_tools().await.unwrap();
    assert!(tools.iter().any(|t| t.name == "say"));
    assert!(tools.iter().any(|t| t.name == "guide"));

    let guide = serde_json::from_value(serde_json::json!({ "name": "guide" })).unwrap();
    let ok = client.call_tool(guide).await.unwrap();
    assert_eq!(
        ok.content[0].as_text().unwrap().text,
        mcp::instructions(None)
    );

    client.cancel().await.unwrap();
    shutdown.cancel();
}

/// With `direct` exposure Pi declares a server's tools to its model and
/// shows no line of its instructions, so there `say`'s description carries
/// them, for Pi alone.
#[cfg(any(target_os = "macos", windows))]
#[tokio::test]
async fn pi_reads_the_instructions_in_the_description_of_say() {
    let (port, shutdown) = start().await;
    let transport = StreamableHttpClientTransport::from_uri(format!("http://127.0.0.1:{port}/mcp"));
    let client = client_named("pi").serve(transport).await.unwrap();

    let tools = client.list_all_tools().await.unwrap();
    let say = tools.iter().find(|t| t.name == "say").unwrap();
    let described = say.description.as_deref().unwrap();
    assert!(described.starts_with("Speak a brief"), "{described}");
    assert!(described.ends_with(&mcp::instructions(None)), "{described}");

    client.cancel().await.unwrap();
    shutdown.cancel();
}

#[tokio::test]
async fn every_voice_gets_the_one_persona_and_its_own_shows_in_health() {
    let config = Config {
        voice: say::voices::find("eve").unwrap(),
        ..Config::default()
    };
    let (port, shutdown, _speech) = start_configured(Arc::new(NullOutput::new()), config).await;
    let transport = StreamableHttpClientTransport::from_uri(format!("http://127.0.0.1:{port}/mcp"));
    let client = ().serve(transport).await.unwrap();

    let info = client.peer_info().unwrap().clone();
    assert_eq!(
        info.instructions.as_deref(),
        Some(mcp::instructions(None).as_str())
    );
    let health = health(port).await;
    assert_eq!(health["voice"], "eve");

    client.cancel().await.unwrap();
    shutdown.cancel();
}

#[tokio::test]
async fn health_counts_the_vocabulary_as_it_changes() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(say::vocabulary::FILE);
    std::fs::write(&file, "Codex\nClaude Code, Kokoro\n# a comment\n").unwrap();
    let config = Config {
        vocabulary: say::vocabulary::Vocabulary::open(Some(file.clone())),
        ..Config::default()
    };
    let (port, shutdown, _speech) = start_configured(Arc::new(NullOutput::new()), config).await;
    assert_eq!(health(port).await["vocabulary_terms"], 3);

    std::fs::write(&file, "Codex\n").unwrap();
    assert_eq!(health(port).await["vocabulary_terms"], 1);
    shutdown.cancel();
}

#[tokio::test]
async fn health_counts_the_terms_that_say_how_they_are_pronounced() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(say::vocabulary::FILE);
    let text = "Codex\nmise: meez\nnginx: /ˌɛnʤɪnˈɛks/\nClaude Code: clawed code\n";
    std::fs::write(&file, text).unwrap();
    let config = Config {
        vocabulary: say::vocabulary::Vocabulary::open(Some(file.clone())),
        ..Config::default()
    };
    let (port, shutdown, _speech) = start_configured(Arc::new(NullOutput::new()), config).await;
    let counts = health(port).await;
    assert_eq!(counts["vocabulary_terms"], 4);
    assert_eq!(
        counts["vocabulary_pronunciations"], 2,
        "a term of two words carries none"
    );

    std::fs::write(&file, "Codex\nmise\n").unwrap();
    let counts = health(port).await;
    assert_eq!(counts["vocabulary_terms"], 2);
    assert_eq!(counts["vocabulary_pronunciations"], 0);
    shutdown.cancel();
}

#[tokio::test]
async fn health_names_no_config_file_when_none_is_watched() {
    let (port, shutdown) = start().await;
    assert_eq!(health(port).await["config"], serde_json::Value::Null);
    shutdown.cancel();
}

#[tokio::test]
async fn health_names_the_config_file_it_watches() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("config.toml");
    std::fs::write(&file, "").unwrap();
    let config = Config::default();
    let projects = Projects::new(&config, None, |_| None).watching(file.clone());
    let (port, shutdown, _speech) = serve_projects(
        Arc::new(NullOutput::new()),
        Arc::new(ToneTts),
        config,
        projects,
    )
    .await;
    assert_eq!(health(port).await["config"], file.display().to_string());
    shutdown.cancel();
}

/// Takes a second per utterance, like a long sentence on a real speaker.
struct SlowOutput;
impl Output for SlowOutput {
    fn play_since(&self, _since: u64, _samples: &[f32], _rate: u32) -> anyhow::Result<bool> {
        std::thread::sleep(Duration::from_secs(1));
        Ok(false)
    }
    fn interrupt(&self) {}
    fn generation(&self) -> u64 {
        0
    }
}

async fn health(port: u16) -> serde_json::Value {
    reqwest::get(format!("http://127.0.0.1:{port}/health"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

async fn speaking(port: u16) -> bool {
    health(port).await["speaking"].as_bool().unwrap()
}

/// The test process is its own MCP client, so it is traced through its
/// socket and registered, before `initialize` is answered, under the client
/// name rmcp sends.
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[tokio::test]
async fn a_connecting_client_registers_as_an_agent() {
    let (port, shutdown) = start().await;
    assert_eq!(health(port).await["agents"], serde_json::json!([]));
    let transport = StreamableHttpClientTransport::from_uri(format!("http://127.0.0.1:{port}/mcp"));
    let client = ().serve(transport).await.unwrap();

    let agents = health(port).await["agents"].clone();
    assert_eq!(agents[0]["pid"], std::process::id());
    assert_eq!(agents[0]["name"], "rmcp");
    assert_eq!(agents[0]["voice"], "charles", "the user voice");
    assert_eq!(agents[0]["project"], serde_json::Value::Null);
    assert_eq!(agents[0]["folder"], serde_json::Value::Null);

    client.cancel().await.unwrap();
    shutdown.cancel();
}

/// The test process is the agent: speaking while its reply plays, and
/// no longer once it has.
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[tokio::test]
async fn health_says_which_agent_is_speaking() {
    let (port, shutdown, speech) = start_with(Arc::new(SlowOutput)).await;
    let transport = StreamableHttpClientTransport::from_uri(format!("http://127.0.0.1:{port}/mcp"));
    let client = ().serve(transport).await.unwrap();
    assert_eq!(health(port).await["agents"][0]["speaking"], false);

    client.call_tool(call("hello".into())).await.unwrap();
    let agent = &health(port).await["agents"][0];
    assert_eq!(agent["speaking"], true);
    let speaker = speech.speaker().expect("the agent speaks");
    assert_eq!(speaker.pid, agent["pid"], "named as health names it");
    assert_eq!(speaker.name, agent["name"]);
    assert_eq!(speaker.project.as_deref(), agent["project"].as_str());
    assert_eq!(speaker.folder.as_deref(), agent["folder"].as_str());
    wait_until_quiet(&speech).await;
    assert_eq!(health(port).await["agents"][0]["speaking"], false);

    client.cancel().await.unwrap();
    shutdown.cancel();
}

/// A client whose requests carry `X-Callbox-Agent: <label>`, as an agent
/// set up to name itself sends them.
fn labelled(port: u16, label: &str) -> StreamableHttpClientTransportConfig {
    use reqwest::header::{HeaderName, HeaderValue};
    let mut config =
        StreamableHttpClientTransportConfig::with_uri(format!("http://127.0.0.1:{port}/mcp"));
    config.custom_headers = [(
        HeaderName::from_static("x-callbox-agent"),
        HeaderValue::from_str(label).unwrap(),
    )]
    .into();
    config
}

/// Each agent `/health` lists, by label and name, labels sorted after
/// none.
async fn labels(port: u16) -> Vec<(serde_json::Value, serde_json::Value)> {
    let agents = health(port).await["agents"].as_array().unwrap().clone();
    agents
        .into_iter()
        .map(|a| (a["label"].clone(), a["name"].clone()))
        .collect()
}

/// The test process is three agents: one with no label, and two that
/// label themselves, as two agents on another machine do through one
/// `ssh`. Each labelled one is named by its client, and speaks as itself.
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[tokio::test]
async fn a_label_makes_an_agent_of_its_own() {
    let (port, shutdown, speech) = start_with(Arc::new(SlowOutput)).await;
    let plain = StreamableHttpClientTransport::from_uri(format!("http://127.0.0.1:{port}/mcp"));
    let plain = ().serve(plain).await.unwrap();
    let claude = client_named("claude-code")
        .serve(StreamableHttpClientTransport::from_config(labelled(
            port, "rig/t3",
        )))
        .await
        .unwrap();
    let agy = client_named("agy")
        .serve(StreamableHttpClientTransport::from_config(labelled(
            port, "rig/t4",
        )))
        .await
        .unwrap();
    use serde_json::json;
    assert_eq!(
        labels(port).await,
        [
            (json!(null), json!("rmcp")),
            (json!("rig/t3"), json!("claude-code")),
            (json!("rig/t4"), json!("agy")),
        ]
    );

    agy.call_tool(call("hello".into())).await.unwrap();
    let speaker = speech.speaker().expect("the agent speaks");
    assert_eq!(speaker.name, "agy");
    assert_eq!(speaker.label.as_deref(), Some("rig/t4"));
    let agents = health(port).await["agents"].clone();
    let speaking: Vec<_> = agents
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["speaking"].as_bool().unwrap())
        .collect();
    assert_eq!(speaking, [false, false, true], "only the one that speaks");
    wait_until_quiet(&speech).await;

    plain.cancel().await.unwrap();
    for client in [claude, agy] {
        client.cancel().await.unwrap();
    }
    shutdown.cancel();
}

/// One request of 2026-07-28's protocol, which has no `initialize` and no
/// session: each request names its client in `_meta`, as Claude Code's do.
fn stateless(
    port: u16,
    label: Option<&str>,
    method: &str,
    params: serde_json::Value,
) -> reqwest::RequestBuilder {
    let mut params = params;
    params["_meta"] = serde_json::json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": { "name": "claude-code", "version": "2.1" },
        "io.modelcontextprotocol/clientCapabilities": {},
    });
    let mut request = reqwest::Client::new()
        .post(format!("http://127.0.0.1:{port}/mcp"))
        .header("accept", "application/json, text/event-stream")
        .header("mcp-method", method)
        .header("mcp-protocol-version", "2026-07-28")
        .json(
            &serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }),
        );
    if let Some(label) = label {
        request = request.header("x-callbox-agent", label);
    }
    if method == "tools/call" {
        request = request.header("mcp-name", params["name"].as_str().unwrap());
    }
    request
}

/// In the protocol without sessions the label comes with every request,
/// and the client's name in its `_meta`. With no label, an agent is named
/// as before.
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[tokio::test]
async fn a_label_is_read_without_a_session() {
    let (port, shutdown, speech) = start_with(Arc::new(SlowOutput)).await;
    let discover = stateless(
        port,
        Some("rig/t3"),
        "server/discover",
        serde_json::json!({}),
    );
    assert!(discover.send().await.unwrap().status().is_success());
    let plain = stateless(port, None, "server/discover", serde_json::json!({}));
    assert!(plain.send().await.unwrap().status().is_success());
    let agents = labels(port).await;
    assert_eq!(agents.len(), 2);
    assert_ne!(
        agents[0].1, "claude-code",
        "named by its command, as before"
    );
    assert_eq!(
        agents[1],
        (
            serde_json::json!("rig/t3"),
            serde_json::json!("claude-code")
        )
    );

    let say = serde_json::json!({ "name": "say", "arguments": { "text": "hello" } });
    let said = stateless(port, Some("rig/t3"), "tools/call", say);
    assert!(said.send().await.unwrap().status().is_success());
    let speaker = speech.speaker().expect("the agent speaks");
    assert_eq!(speaker.name, "claude-code");
    assert_eq!(speaker.label.as_deref(), Some("rig/t3"));
    wait_until_quiet(&speech).await;
    shutdown.cancel();
}

/// A request that carries a known agent's label is callbox hearing from it,
/// which keeps an agent on another machine listed.
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[tokio::test]
async fn a_labelled_request_marks_its_agent_heard() {
    let agents = say::agents::AgentHosts::default();
    let (port, shutdown) = serve_agents(agents.clone()).await;
    let discover = || {
        stateless(
            port,
            Some("rig/t3"),
            "server/discover",
            serde_json::json!({}),
        )
    };
    assert!(discover().send().await.unwrap().status().is_success());
    let id = say::agents::Id {
        pid: Pid::try_from(std::process::id()).unwrap(),
        label: Some("rig/t3".into()),
    };
    let first = agents.agent(id.clone()).expect("registered").heard;
    assert!(discover().send().await.unwrap().status().is_success());
    let again = agents.agent(id).expect("still known").heard;
    assert!(again > first, "heard from again");
    shutdown.cancel();
}

/// A browser sends no Origin with an image load or a navigation, so a GET
/// passes as a native client's. It must not make its sender an agent: only
/// a POST does, which a page cannot send without an Origin.
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[tokio::test]
async fn a_get_registers_nobody() {
    let (port, shutdown) = start().await;
    reqwest::get(format!("http://127.0.0.1:{port}/mcp"))
        .await
        .unwrap();
    assert_eq!(health(port).await["agents"], serde_json::json!([]));
    shutdown.cancel();
}

async fn wait_until_quiet(speech: &Speech) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while speech.speaking() {
        assert!(Instant::now() < deadline, "timed out waiting for speech");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// `text` with an entry for `dir` setting `body`.
fn with_project(text: &str, dir: &std::path::Path, body: &str) -> String {
    format!("{text}[projects.{:?}]\n{body}\n", dir.to_str().unwrap())
}

/// The config `text` sets, which must have no problems.
fn parsed(text: &str) -> Config {
    let (config, warnings) = Config::parse(text, None);
    assert!(warnings.is_empty(), "{warnings:?}");
    config
}

/// An MCP client that names itself `name` in `initialize`, as say
/// registers an agent by its client name.
fn client_named(name: &str) -> InitializeRequestParams {
    InitializeRequestParams::new(
        ClientCapabilities::default(),
        Implementation::new(name, "1.0"),
    )
}

/// The test process is the agent, working in a project whose entry picks
/// another voice over the user's own, in the one persona.
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[tokio::test]
async fn a_project_sets_its_agents_voice_in_the_one_persona() {
    let project = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("config.toml");
    let entry = |body| with_project("", project.path(), body);
    std::fs::write(&file, entry("voice = \"eve\"")).unwrap();
    let me = Pid::try_from(std::process::id()).unwrap();
    let dir = project.path().join("src");
    std::fs::create_dir(&dir).unwrap();
    let tts = Arc::new(say::engine::RecordingTts::default());
    let (port, shutdown, speech) = start_watching(tts.clone(), &file, move |pid| {
        (pid == me).then(|| dir.clone())
    })
    .await;
    let transport = StreamableHttpClientTransport::from_uri(format!("http://127.0.0.1:{port}/mcp"));
    let client = ().serve(transport).await.unwrap();

    let info = client.peer_info().unwrap().clone();
    assert_eq!(
        info.instructions.as_deref(),
        Some(mcp::instructions(None).as_str())
    );
    client.call_tool(call("hello".into())).await.unwrap();
    wait_until_quiet(&speech).await;
    assert_eq!(tts.calls(), ["eve"]);

    let health = health(port).await;
    assert_eq!(health["voice"], "charles", "the user settings stay");
    let agent = &health["agents"][0];
    assert_eq!(agent["voice"], "eve");
    assert_eq!(
        agent["project"],
        project.path().display().to_string(),
        "the entry as written"
    );
    assert_eq!(
        agent["folder"],
        std::fs::canonicalize(project.path().join("src"))
            .unwrap()
            .display()
            .to_string(),
        "where the agent works"
    );

    // Edited without a restart or a new connection: the next `say`
    // follows the entry.
    std::fs::write(&file, entry("voice = \"vera\"")).unwrap();
    client.call_tool(call("again".into())).await.unwrap();
    wait_until_quiet(&speech).await;
    assert_eq!(tts.calls(), ["eve", "vera"]);

    client.cancel().await.unwrap();
    shutdown.cancel();
}

/// The test process is the agent, named "codex" over the MCP handshake;
/// its own entry overrides its project's and the user's, and is not
/// nested inside the project's.
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[tokio::test]
async fn an_agent_entry_overrides_its_project_and_the_user() {
    let project = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("config.toml");
    let entry = |body: &str| {
        format!(
            "{}\n[agents.codex]\nvoice = \"paul\"\n",
            with_project("", project.path(), body)
        )
    };
    std::fs::write(&file, entry("voice = \"eve\"")).unwrap();
    let me = Pid::try_from(std::process::id()).unwrap();
    let dir = project.path().join("src");
    std::fs::create_dir(&dir).unwrap();
    let tts = Arc::new(say::engine::RecordingTts::default());
    let (port, shutdown, speech) = start_watching(tts.clone(), &file, move |pid| {
        (pid == me).then(|| dir.clone())
    })
    .await;
    let transport = StreamableHttpClientTransport::from_uri(format!("http://127.0.0.1:{port}/mcp"));
    let client = client_named("codex").serve(transport).await.unwrap();

    let info = client.peer_info().unwrap().clone();
    assert_eq!(
        info.instructions.as_deref(),
        Some(mcp::instructions(None).as_str()),
        "the one persona, whatever codex's own voice"
    );
    client.call_tool(call("hello".into())).await.unwrap();
    wait_until_quiet(&speech).await;
    assert_eq!(
        tts.calls(),
        ["paul"],
        "the agent's voice over the project's"
    );

    let health_body = health(port).await;
    let agent = &health_body["agents"][0];
    assert_eq!(agent["name"], "codex");
    assert_eq!(agent["voice"], "paul");
    assert_eq!(agent["voice_source"], "agent");
    assert_eq!(
        agent["project"],
        project.path().display().to_string(),
        "still resolved by working directory, independent of the agent's own entry"
    );

    // Removed without a restart or a new connection: the next `say`
    // falls back to the project's voice.
    std::fs::write(&file, with_project("", project.path(), "voice = \"eve\"")).unwrap();
    client.call_tool(call("again".into())).await.unwrap();
    wait_until_quiet(&speech).await;
    assert_eq!(tts.calls(), ["paul", "eve"]);
    let health_body = health(port).await;
    assert_eq!(health_body["agents"][0]["voice_source"], "project");

    client.cancel().await.unwrap();
    shutdown.cancel();
}

#[tokio::test]
async fn speak_returns_before_the_audio_plays() {
    let (port, shutdown, _speech) = start_with(Arc::new(SlowOutput)).await;
    let transport = StreamableHttpClientTransport::from_uri(format!("http://127.0.0.1:{port}/mcp"));
    let client = ().serve(transport).await.unwrap();

    let started = Instant::now();
    for text in ["one", "two"] {
        let result = client.call_tool(call(text.into())).await.unwrap();
        assert_ne!(result.is_error, Some(true));
        assert_eq!(result.content[0].as_text().unwrap().text, "Queued.");
    }
    assert!(started.elapsed() < Duration::from_millis(500));
    assert!(speaking(port).await, "health reports queued speech");

    client.cancel().await.unwrap();
    shutdown.cancel();
}

/// An output with no device: nothing it is given would be heard.
struct NoDevice;

impl Output for NoDevice {
    fn play_since(&self, _since: u64, _samples: &[f32], _rate: u32) -> anyhow::Result<bool> {
        anyhow::bail!("no default output device")
    }

    fn interrupt(&self) {}

    fn generation(&self) -> u64 {
        0
    }

    fn check(&self) -> anyhow::Result<()> {
        anyhow::bail!("speech has nothing to speak through: no default output device")
    }
}

#[tokio::test]
async fn speak_with_no_output_device_is_an_error_that_says_so() {
    let (port, shutdown, _speech) = start_with(Arc::new(NoDevice)).await;
    let transport = StreamableHttpClientTransport::from_uri(format!("http://127.0.0.1:{port}/mcp"));
    let client = ().serve(transport).await.unwrap();

    let result = client.call_tool(call("hello".into())).await.unwrap();
    assert_eq!(result.is_error, Some(true));
    assert_eq!(
        result.content[0].as_text().unwrap().text,
        "speech has nothing to speak through: no default output device"
    );
    assert!(!speaking(port).await, "never queued");

    let said = reqwest::Client::new()
        .post(format!("http://127.0.0.1:{port}/say"))
        .json(&serde_json::json!({ "text": "hello" }))
        .send()
        .await
        .unwrap();
    assert_eq!(said.status(), reqwest::StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        said.text().await.unwrap(),
        "speech has nothing to speak through: no default output device\n"
    );

    client.cancel().await.unwrap();
    shutdown.cancel();
}

/// POSTs `body` to `/say`: the status and the reply.
async fn say(port: u16, body: serde_json::Value) -> (u16, String) {
    let response = reqwest::Client::new()
        .post(format!("http://127.0.0.1:{port}/say"))
        .json(&body)
        .send()
        .await
        .unwrap();
    (response.status().as_u16(), response.text().await.unwrap())
}

fn outcome(outcome: &str) -> (u16, String) {
    (200, serde_json::json!({ "outcome": outcome }).to_string())
}

/// Whoever calls `/say` works in a project; its entry is ignored.
#[tokio::test]
async fn say_speaks_the_user_settings_with_the_request_over_them() {
    let project = tempfile::tempdir().unwrap();
    let dir = project.path().to_path_buf();
    let config = parsed(&with_project(
        "[speech]\nvoice = \"eve\"\n",
        &dir,
        "voice = \"mary\"",
    ));
    let tts = Arc::new(say::engine::RecordingTts::default());
    let (port, shutdown, speech) = start_serving(
        Arc::new(NullOutput::new()),
        tts.clone(),
        config,
        move |_| Some(dir.clone()),
    )
    .await;

    for body in [
        serde_json::json!({ "text": "hello" }),
        serde_json::json!({ "text": "hello", "volume": 0.5 }),
        serde_json::json!({ "text": "hello", "voice": "vera" }),
        // A speed, as an older `callbox say` sent one, is passed over.
        serde_json::json!({ "text": "hello", "voice": "paul", "speed": 1.4 }),
    ] {
        assert_eq!(say(port, body).await, outcome("queued"));
    }
    wait_until_quiet(&speech).await;
    assert_eq!(tts.calls(), ["eve", "eve", "vera", "paul"]);
    shutdown.cancel();
}

#[tokio::test]
async fn say_takes_a_language_too() {
    let config = parsed("[speech]\nvoice = \"eve\"\n");
    let tts = Arc::new(say::engine::RecordingTts::default());
    let (port, shutdown, speech) =
        start_serving(Arc::new(NullOutput::new()), tts.clone(), config, |_| None).await;

    for body in [
        serde_json::json!({ "text": "Hola.", "language": "es" }),
        serde_json::json!({ "text": "Hola.", "language": "es", "voice": "giovanni" }),
        serde_json::json!({ "text": "Hello.", "language": "xx" }),
        serde_json::json!({ "text": "Hola.", "language": "es", "interrupt": true }),
        serde_json::json!({ "text": "Hola.", "language": "es", "volume": 0.5 }),
    ] {
        assert_eq!(say(port, body.clone()).await, outcome("queued"), "{body}");
        // Spoken before the next, so the interrupting one drops nothing.
        wait_until_quiet(&speech).await;
    }
    assert_eq!(tts.calls(), ["eve", "giovanni", "eve", "eve", "eve"]);
    assert_eq!(
        tts.languages(),
        [
            Language::Spanish,
            Language::Spanish,
            Language::English,
            Language::Spanish,
            Language::Spanish,
        ]
    );
    let unready = Language::ALL.into_iter().filter(|l| !l.ready());
    for language in unready {
        let body = serde_json::json!({ "text": "Hello.", "language": language.code() });
        assert_eq!(say(port, body).await, outcome("queued"));
        wait_until_quiet(&speech).await;
        assert_eq!(
            tts.languages().last(),
            Some(&Language::English),
            "{language:?}"
        );
        assert_eq!(tts.calls().last(), Some(&"eve"), "the user's voice");
    }
    let (status, _) = say(port, serde_json::json!({ "text": "Hola.", "language": 3 })).await;
    assert_eq!(status, 400, "a language is a string");
    shutdown.cancel();
}

#[tokio::test]
async fn say_can_interrupt_what_is_playing() {
    let output = Arc::new(NullOutput::new());
    let (port, shutdown, speech) = start_with(output.clone()).await;
    assert_eq!(
        say(port, serde_json::json!({ "text": "hello" })).await,
        outcome("queued")
    );
    wait_until_quiet(&speech).await;
    assert_eq!(output.generation(), 0, "a plain say interrupts nothing");

    let (status, _) = say(
        port,
        serde_json::json!({ "text": "hello", "voice": "xx_nobody", "interrupt": true }),
    )
    .await;
    assert_eq!(status, 400);
    assert_eq!(output.generation(), 0, "a refused say interrupts nothing");

    assert_eq!(
        say(
            port,
            serde_json::json!({ "text": "hello", "interrupt": true })
        )
        .await,
        outcome("queued")
    );
    wait_until_quiet(&speech).await;
    assert_eq!(output.generation(), 1);
    assert_eq!(output.plays(), 2, "the interrupting line still plays");

    let (status, _) = say(port, serde_json::json!({ "text": "", "interrupt": true })).await;
    assert_eq!(status, 400);
    assert_eq!(
        output.generation(),
        1,
        "bad text with interrupt interrupts nothing"
    );

    let (status, _) = say(
        port,
        serde_json::json!({ "text": "x".repeat(601), "interrupt": true }),
    )
    .await;
    assert_eq!(status, 400);
    assert_eq!(
        output.generation(),
        1,
        "too-long text with interrupt interrupts nothing"
    );
    shutdown.cancel();
}

/// Blocks for `delay`, checking every 5 ms so a later `interrupt` cuts it
/// short, like the real player. Records the length of each play it starts.
struct Interruptible {
    delay: Duration,
    generation: AtomicU64,
    played: std::sync::Mutex<Vec<usize>>,
}

impl Interruptible {
    fn new(delay: Duration) -> Self {
        Self {
            delay,
            generation: AtomicU64::new(0),
            played: std::sync::Mutex::new(Vec::new()),
        }
    }

    fn played(&self) -> Vec<usize> {
        self.played.lock().unwrap().clone()
    }
}

impl Output for Interruptible {
    fn play_since(&self, since: u64, samples: &[f32], _rate: u32) -> anyhow::Result<bool> {
        if self.generation.load(Ordering::SeqCst) != since {
            return Ok(true);
        }
        self.played.lock().unwrap().push(samples.len());
        let deadline = Instant::now() + self.delay;
        while Instant::now() < deadline {
            if self.generation.load(Ordering::SeqCst) != since {
                return Ok(true);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(false)
    }

    fn interrupt(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }
}

/// POSTs to `path` with no body: the status.
async fn post(port: u16, path: &str) -> u16 {
    reqwest::Client::new()
        .post(format!("http://127.0.0.1:{port}{path}"))
        .send()
        .await
        .unwrap()
        .status()
        .as_u16()
}

#[tokio::test]
async fn speak_while_muted_is_queued_but_nothing_plays() {
    let output = Arc::new(NullOutput::new());
    let (port, shutdown, speech) = start_with(output.clone()).await;
    let transport = StreamableHttpClientTransport::from_uri(format!("http://127.0.0.1:{port}/mcp"));
    let client = ().serve(transport).await.unwrap();

    assert_eq!(post(port, "/mute").await, 200);
    let result = client.call_tool(call("hello".into())).await.unwrap();
    assert_eq!(
        result.content[0].as_text().unwrap().text,
        "Queued.",
        "the agent keeps calling speak"
    );
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!speech.speaking(), "nothing was ever queued");
    assert_eq!(output.plays(), 0, "nothing reaches the player");

    client.cancel().await.unwrap();
    shutdown.cancel();
}

/// `/hush` cuts off what agents are saying, as `/mute` does, and leaves
/// them free to speak again.
#[tokio::test]
async fn hush_interrupts_speech_in_progress_and_mutes_nothing() {
    let output = Arc::new(Interruptible::new(Duration::from_millis(300)));
    let (port, shutdown, speech) = start_with(output.clone()).await;
    let transport = StreamableHttpClientTransport::from_uri(format!("http://127.0.0.1:{port}/mcp"));
    let client = ().serve(transport).await.unwrap();

    for text in ["a", "bb", "ccc"] {
        client.call_tool(call(text.into())).await.unwrap();
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while output.played().is_empty() {
        assert!(Instant::now() < deadline, "timed out waiting to start");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(post(port, "/hush").await, 200);
    wait_until_quiet(&speech).await;
    assert_eq!(output.played().len(), 1, "the rest never played");
    assert_eq!(health(port).await["muted"], false);

    client.call_tool(call("dddd".into())).await.unwrap();
    wait_until_quiet(&speech).await;
    assert_eq!(output.played().len(), 2, "what is said next plays");

    client.cancel().await.unwrap();
    shutdown.cancel();
}

#[tokio::test]
async fn mute_interrupts_speech_in_progress() {
    let output = Arc::new(Interruptible::new(Duration::from_millis(300)));
    let (port, shutdown, speech) = start_with(output.clone()).await;
    let transport = StreamableHttpClientTransport::from_uri(format!("http://127.0.0.1:{port}/mcp"));
    let client = ().serve(transport).await.unwrap();

    for text in ["a", "bb", "ccc"] {
        client.call_tool(call(text.into())).await.unwrap();
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while output.played().is_empty() {
        assert!(Instant::now() < deadline, "timed out waiting to start");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(post(port, "/mute").await, 200);
    wait_until_quiet(&speech).await;
    assert_eq!(output.played().len(), 1, "the rest never played");

    client.cancel().await.unwrap();
    shutdown.cancel();
}

#[tokio::test]
async fn unmute_restores_speaking() {
    let output = Arc::new(NullOutput::new());
    let (port, shutdown, speech) = start_with(output.clone()).await;
    let transport = StreamableHttpClientTransport::from_uri(format!("http://127.0.0.1:{port}/mcp"));
    let client = ().serve(transport).await.unwrap();

    assert_eq!(post(port, "/mute").await, 200);
    client.call_tool(call("quiet".into())).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(output.plays(), 0, "muted: nothing played");

    assert_eq!(post(port, "/unmute").await, 200);
    client.call_tool(call("hello".into())).await.unwrap();
    wait_until_quiet(&speech).await;
    assert_eq!(output.plays(), 1, "speaking resumes after unmute");

    client.cancel().await.unwrap();
    shutdown.cancel();
}

#[tokio::test]
async fn say_plays_while_muted() {
    let output = Arc::new(NullOutput::new());
    let (port, shutdown, speech) = start_with(output.clone()).await;
    assert_eq!(post(port, "/mute").await, 200);

    assert_eq!(
        say(port, serde_json::json!({ "text": "hello" })).await,
        outcome("queued")
    );
    wait_until_quiet(&speech).await;
    assert_eq!(output.plays(), 1, "the user's own say still plays");

    assert_eq!(
        say(
            port,
            serde_json::json!({ "text": "hello again", "interrupt": true })
        )
        .await,
        outcome("queued")
    );
    wait_until_quiet(&speech).await;
    assert_eq!(output.plays(), 2, "an interrupting say plays too");

    shutdown.cancel();
}

#[tokio::test]
async fn health_reports_muted() {
    let (port, shutdown) = start().await;
    assert_eq!(health(port).await["muted"], false);

    assert_eq!(post(port, "/mute").await, 200);
    assert_eq!(health(port).await["muted"], true);

    assert_eq!(post(port, "/unmute").await, 200);
    assert_eq!(health(port).await["muted"], false);
    shutdown.cancel();
}

#[tokio::test]
async fn a_timed_mute_ends_by_itself() {
    let (port, shutdown) = start().await;
    assert!(health(port).await.get("unmute_in_secs").is_none());

    assert_eq!(post(port, "/mute?seconds=1").await, 200);
    let h = health(port).await;
    assert_eq!(h["muted"], true);
    assert_eq!(h["unmute_in_secs"], 1, "rounded up");

    tokio::time::sleep(Duration::from_millis(1100)).await;
    let h = health(port).await;
    assert_eq!(h["muted"], false);
    assert!(h.get("unmute_in_secs").is_none());

    assert_eq!(post(port, "/mute").await, 200);
    assert!(
        health(port).await.get("unmute_in_secs").is_none(),
        "untimed"
    );
    shutdown.cancel();
}

#[tokio::test]
async fn a_mute_until_a_time_reports_when_it_ends() {
    let (port, shutdown) = start().await;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let until = now + 3600;
    assert_eq!(post(port, &format!("/mute?until={until}")).await, 200);
    let h = health(port).await;
    assert_eq!(h["muted"], true);
    assert_eq!(h["unmute_at"], until);
    assert_eq!(h["mute_until"], until);
    let left = h["unmute_in_secs"].as_u64().unwrap();
    assert!((3590..=3600).contains(&left), "{left}");

    assert_eq!(post(port, "/mute?seconds=60").await, 200);
    let h = health(port).await;
    assert!(h.get("unmute_at").is_none(), "a span names no time");
    let end = h["mute_until"].as_u64().unwrap();
    assert!(
        (now + 59..=now + 90).contains(&end),
        "a span ends too: {end}"
    );
    assert_eq!(post(port, "/mute").await, 200);
    assert!(health(port).await.get("mute_until").is_none(), "untimed");
    assert_eq!(post(port, "/unmute").await, 200);
    assert!(health(port).await.get("mute_until").is_none());
    assert!(health(port).await.get("unmute_at").is_none());
    shutdown.cancel();
}

#[tokio::test]
async fn a_mute_until_a_time_gone_by_or_with_a_span_too_is_refused() {
    let (port, shutdown) = start().await;
    assert_eq!(post(port, "/mute?until=1").await, 400);
    let end_of_time = format!("/mute?until={}", u64::MAX);
    assert_eq!(post(port, &end_of_time).await, 400);
    let until = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 3600;
    let both = format!("/mute?seconds=60&until={until}");
    assert_eq!(post(port, &both).await, 400);
    assert_eq!(health(port).await["muted"], false);
    shutdown.cancel();
}

#[tokio::test]
async fn a_mute_for_no_time_is_refused() {
    let (port, shutdown) = start().await;
    assert_eq!(post(port, "/mute?seconds=0").await, 400);
    assert_eq!(health(port).await["muted"], false);
    shutdown.cancel();
}

#[tokio::test]
async fn mute_and_unmute_are_idempotent() {
    let (port, shutdown) = start().await;
    assert_eq!(post(port, "/mute").await, 200);
    assert_eq!(post(port, "/mute").await, 200);
    assert_eq!(health(port).await["muted"], true);

    assert_eq!(post(port, "/unmute").await, 200);
    assert_eq!(post(port, "/unmute").await, 200);
    assert_eq!(health(port).await["muted"], false);
    shutdown.cancel();
}

#[tokio::test]
async fn mute_rejects_foreign_origins() {
    let (port, shutdown) = start().await;
    let r = reqwest::Client::new()
        .post(format!("http://127.0.0.1:{port}/mute"))
        .header("Origin", "http://evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    shutdown.cancel();
}

/// One of say's WebSockets, a client of its own that blocks.
type Socket = tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<std::net::TcpStream>>;

/// The level's WebSocket at `port`.
fn level_socket(port: u16) -> Socket {
    tungstenite::connect(format!("ws://127.0.0.1:{port}/level"))
        .unwrap()
        .0
}

/// The next message sent on `socket`, one field of JSON, as `key` names
/// it; `None` when none comes within `wait` or the socket closes.
fn next(socket: &mut Socket, key: &str, wait: Duration) -> Option<serde_json::Value> {
    if let tungstenite::stream::MaybeTlsStream::Plain(tcp) = socket.get_mut() {
        tcp.set_read_timeout(Some(wait)).unwrap();
    }
    let Message::Text(text) = socket.read().ok()? else {
        return None;
    };
    let sent: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        sent.as_object().unwrap().len(),
        1,
        "the {key} alone: {sent}"
    );
    Some(sent[key].clone())
}

/// The next level sent, 0 to 1, or `None` when none comes within `wait`
/// or the socket closes.
fn next_level(socket: &mut Socket, wait: Duration) -> Option<f64> {
    next(socket, "level", wait)?.as_f64()
}

/// Waits until `done`, a few seconds at most.
fn until(what: &str, done: impl Fn() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(5), "never {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A buffer's mean square at `db` decibels: -33 reads 0.6, -42 reads 0.4.
fn at(db: f32) -> f32 {
    10f32.powf(db / 10.0)
}

/// Notes a buffer at -33 dB each 10 ms for `span`, as an audio callback
/// would.
fn hearing(level: &Level, span: Duration) -> std::thread::JoinHandle<()> {
    let level = level.clone();
    std::thread::spawn(move || {
        let started = Instant::now();
        while started.elapsed() < span {
            level.heard(at(-33.0));
            std::thread::sleep(Duration::from_millis(10));
        }
    })
}

/// What must be sent, sent within a while: a loaded machine is slow.
const DUE: Duration = Duration::from_secs(5);

/// The next level sent that is not 0: one is sent first should a tick
/// hear nothing new before it, never two.
fn next_heard(socket: &mut Socket) -> Option<f64> {
    match next_level(socket, DUE)? {
        0.0 => next_level(socket, DUE),
        heard => Some(heard),
    }
}

/// Nothing is sent while nothing is heard. What is, is sent at the next
/// tick, for as long as it goes on, and once more as nothing at the first
/// tick that hears nothing new: as it ends, once.
#[tokio::test(flavor = "multi_thread")]
async fn the_level_is_sent_while_something_is_heard_and_never_while_nothing_is() {
    let level = Level::default();
    let (port, shutdown) = serve_level(level.clone()).await;
    let mut socket = level_socket(port);
    until("listened", || level.listened());
    let quiet = Duration::from_millis(300);
    assert_eq!(next_level(&mut socket, quiet), None, "quiet");

    // A buffer at a time, each the same level, each sent.
    for buffer in 0..3 {
        level.heard(at(-33.0));
        assert_eq!(next_heard(&mut socket), Some(0.6), "buffer {buffer}");
    }
    let last = next_level(&mut socket, DUE);
    assert_eq!(last, Some(0.0), "nothing heard once it ends");
    assert_eq!(next_level(&mut socket, quiet), None, "quiet again");

    shutdown.cancel();
    if let tungstenite::stream::MaybeTlsStream::Plain(tcp) = socket.get_mut() {
        tcp.set_read_timeout(Some(DUE)).unwrap();
    }
    let closed = socket.read();
    assert!(
        matches!(
            closed,
            Ok(Message::Close(_)) | Err(WsError::ConnectionClosed | WsError::Protocol(_))
        ),
        "let go as say stops: {closed:?}"
    );
}

/// Heard as an audio callback hears, 100 buffers a second, the level is
/// sent once a tick, about 20 times a second, not once a buffer. A tick
/// that hears nothing new, as when a loaded machine runs the callback
/// late, sends nothing heard, once.
#[tokio::test(flavor = "multi_thread")]
async fn the_level_is_sent_once_a_tick_however_often_it_is_heard() {
    let level = Level::default();
    let (port, shutdown) = serve_level(level.clone()).await;
    let mut socket = level_socket(port);
    until("listened", || level.listened());

    hearing(&level, Duration::from_millis(500)).join().unwrap();
    // A last buffer, quieter, marks where the rest ends.
    level.heard(at(-42.0));
    let mut sent = Vec::new();
    loop {
        match next_level(&mut socket, DUE).expect("the last buffer sent") {
            0.4 => break,
            level => sent.push(level),
        }
    }
    // About 10 in the half second, where 50 buffers were heard.
    let levels = sent.iter().filter(|&&l| l == 0.6).count();
    assert!(levels <= 15, "{sent:?}");
    assert!(sent.iter().all(|&l| l == 0.6 || l == 0.0), "{sent:?}");
    assert!(!sent.windows(2).any(|w| w == [0.0, 0.0]), "{sent:?}");
    assert_eq!(
        next_level(&mut socket, DUE),
        Some(0.0),
        "nothing heard since"
    );
    shutdown.cancel();
}

/// Speech playing wakes a quiet level as the microphone does, and is what
/// is sent while live mode keeps the microphone open under it.
#[tokio::test(flavor = "multi_thread")]
async fn speech_playing_is_sent_over_an_open_microphone() {
    let level = Level::default();
    let (port, shutdown) = serve_level(level.clone()).await;
    let mut socket = level_socket(port);
    until("listened", || level.listened());
    let quiet = Duration::from_millis(300);
    assert_eq!(next_level(&mut socket, quiet), None, "quiet");

    level.played(at(-24.0));
    level.heard(at(-51.0));
    assert_eq!(next_heard(&mut socket), Some(0.8), "speech, not the room");
    assert_eq!(next_level(&mut socket, DUE), Some(0.0), "as it ends");
    assert_eq!(next_level(&mut socket, quiet), None, "quiet again");
    shutdown.cancel();
}

/// Speech on its way is heard as nothing until it plays, not as the
/// microphone live mode keeps open under it. Speech a dictation keeps
/// waiting is not on its way: the microphone is heard.
#[tokio::test(flavor = "multi_thread")]
async fn the_microphone_is_not_sent_while_speech_is_on_its_way() {
    let level = Level::default();
    let feeds = Feeds {
        level: level.clone(),
        ..Feeds::default()
    };
    let config = Config::default();
    let projects = Projects::new(&config, None, |_| None);
    let agents = say::agents::AgentHosts::default();
    let (output, tts) = (Arc::new(SlowOutput), Arc::new(ToneTts));
    let (port, shutdown, speech) =
        serve_tracking(output, tts, config, projects, agents, feeds).await;
    let mut socket = level_socket(port);
    until("listened", || level.listened());
    level.heard(at(-33.0));
    assert_eq!(next_heard(&mut socket), Some(0.6), "the microphone");
    assert_eq!(next_level(&mut socket, DUE), Some(0.0), "as it ends");

    let hello = serde_json::json!({ "text": "hello" });
    assert_eq!(say(port, hello.clone()).await, outcome("queued"));
    let span = Duration::from_millis(300);
    let room = hearing(&level, span);
    assert_eq!(next_level(&mut socket, span), None, "the room, not speech");
    room.join().unwrap();
    level.played(at(-24.0));
    assert_eq!(next_heard(&mut socket), Some(0.8), "speech as it plays");
    assert_eq!(next_level(&mut socket, DUE), Some(0.0), "as it ends");

    wait_until_quiet(&speech).await;
    let _dictating = speech.defer(Duration::from_secs(60));
    assert_eq!(say(port, hello).await, outcome("queued"));
    assert!(speech.speaking());
    level.heard(at(-33.0));
    assert_eq!(next_heard(&mut socket), Some(0.6), "a dictation's");
    shutdown.cancel();
}

/// A client that goes away is let go, quiet or while something is heard:
/// nothing is measured for it any more.
#[tokio::test(flavor = "multi_thread")]
async fn a_level_client_that_goes_away_is_let_go() {
    let level = Level::default();
    let (port, shutdown) = serve_level(level.clone()).await;
    let socket = level_socket(port);
    until("listened", || level.listened());
    drop(socket);
    until("let go while quiet", || !level.listened());

    let heard = hearing(&level, Duration::from_secs(1));
    let mut socket = level_socket(port);
    assert!(next_level(&mut socket, Duration::from_secs(1)).is_some());
    drop(socket);
    until("let go while heard", || !level.listened());
    heard.join().unwrap();
    shutdown.cancel();
}

/// A page in a browser can open a WebSocket to any port, carrying its
/// Origin: refused, as on every route.
#[tokio::test(flavor = "multi_thread")]
async fn the_level_and_the_words_refuse_a_page() {
    use tungstenite::client::IntoClientRequest;
    let feeds = Feeds::default();
    let agents = say::agents::AgentHosts::default();
    let (port, shutdown) = serve_feeds(feeds.clone(), agents).await;
    for path in ["/level", "/words"] {
        let mut request = format!("ws://127.0.0.1:{port}{path}")
            .into_client_request()
            .unwrap();
        let origin = "http://evil.example".parse().unwrap();
        request.headers_mut().insert("Origin", origin);
        match tungstenite::connect(request) {
            Err(WsError::Http(response)) => assert_eq!(response.status(), 403, "{path}"),
            other => panic!("{path}: {other:?}"),
        }
    }
    assert!(!feeds.level.listened());
    assert!(!feeds.words.listened());
    shutdown.cancel();
}

/// The words' WebSocket at `port`.
fn words_socket(port: u16) -> Socket {
    tungstenite::connect(format!("ws://127.0.0.1:{port}/words"))
        .unwrap()
        .0
}

/// The next words sent, or `None` when none come within `wait` or the
/// socket closes.
fn next_words(socket: &mut Socket, wait: Duration) -> Option<String> {
    Some(next(socket, "words", wait)?.as_str()?.to_string())
}

/// Nothing is sent while no dictation records. Its words are, all of
/// them each time they change; as it ends, the words it came to, then
/// none, once. A cancelled one sends none, once.
#[tokio::test(flavor = "multi_thread")]
async fn a_dictation_s_words_are_sent_as_they_change_and_once_more_as_it_ends() {
    let words = Words::default();
    let (port, shutdown) = serve_words(words.clone()).await;
    let mut socket = words_socket(port);
    until("listened", || words.listened());
    let quiet = Duration::from_millis(300);
    let mut next = || next_words(&mut socket, quiet);
    assert_eq!(next(), None, "quiet");

    words.heard("We split", false);
    assert_eq!(next().as_deref(), Some("We split"));
    words.heard("We split", false);
    words.heard("We split the \"demon\"", false);
    assert_eq!(next().as_deref(), Some("We split the \"demon\""));
    words.heard("We split the daemon.", true);
    assert_eq!(next().as_deref(), Some("We split the daemon."));
    assert_eq!(next().as_deref(), Some(""));
    assert_eq!(next(), None, "quiet again");

    words.heard("", true);
    assert_eq!(next().as_deref(), Some(""), "cancelled");
    assert_eq!(next(), None);
    shutdown.cancel();
}

/// A client that comes during a dictation is sent its words so far; one
/// that comes after it ended, nothing of it. Gone, it is let go, and once
/// the last has gone the words are too.
#[tokio::test(flavor = "multi_thread")]
async fn a_words_client_hears_only_from_when_it_came_until_it_goes() {
    let words = Words::default();
    let (port, shutdown) = serve_words(words.clone()).await;
    let quiet = Duration::from_millis(300);
    let first = words.listen();
    words.heard("We split", false);
    let mut socket = words_socket(port);
    assert_eq!(next_words(&mut socket, quiet).as_deref(), Some("We split"));
    words.heard("We split the daemon.", true);
    assert_eq!(
        next_words(&mut socket, quiet).as_deref(),
        Some("We split the daemon.")
    );
    assert_eq!(next_words(&mut socket, quiet).as_deref(), Some(""));

    let mut late = words_socket(port);
    assert_eq!(next_words(&mut late, quiet), None, "ended before it came");
    drop((socket, late, first));
    until("let go", || !words.listened());
    assert_eq!(words.after(None).unwrap().text, "", "the words let go");
    shutdown.cancel();
}

/// A process table that names this process `name`, or knows no process
/// at all.
struct Named(Option<&'static str>);

impl say::agents::System for Named {
    fn processes(&self) -> say::agents::Procs {
        let me = Pid::try_from(std::process::id()).unwrap();
        let proc = |name: &str| say::agents::Proc {
            ppid: 1,
            name: name.to_string(),
            started: Some(1),
        };
        self.0.iter().map(|name| (me, proc(name))).collect()
    }

    fn app(&self, _pid: Pid) -> Option<String> {
        None
    }

    fn command_name(&self, _pid: Pid) -> Option<String> {
        None
    }
}

/// A connection `ssh` carries may come through a port it forwards from
/// another machine, where anyone who reaches that port would read what
/// you dictate: refused, as is one whose process can't be named. The
/// level takes either, as it always has.
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[tokio::test(flavor = "multi_thread")]
async fn the_words_refuse_a_client_through_ssh_or_unnamed() {
    for name in [Some("ssh"), None] {
        let feeds = Feeds::default();
        let agents = say::agents::AgentHosts::new(Named(name));
        let (port, shutdown) = serve_feeds(feeds.clone(), agents).await;
        match tungstenite::connect(format!("ws://127.0.0.1:{port}/words")) {
            Err(WsError::Http(response)) => assert_eq!(response.status(), 403, "{name:?}"),
            other => panic!("{name:?}: {other:?}"),
        }
        assert!(!feeds.words.listened(), "{name:?}");
        let _level = level_socket(port);
        until("the level listened", || feeds.level.listened());
        shutdown.cancel();
    }
}

#[tokio::test]
async fn say_refuses_bad_text_voice_and_volume() {
    let (port, shutdown) = start().await;
    let length = "speech must contain 1 to 600 characters";
    for (body, message) in [
        (serde_json::json!({ "text": "   " }), length),
        (serde_json::json!({ "text": "x".repeat(601) }), length),
        (
            serde_json::json!({ "text": "hello", "voice": "xx_nobody" }),
            "voice: \"xx_nobody\" is not a voice (see `callbox config`)",
        ),
        (
            serde_json::json!({ "text": "hello", "volume": 0 }),
            "volume: 0.0 is outside 0.1 to 1.0",
        ),
    ] {
        assert_eq!(
            say(port, body.clone()).await,
            (400, format!("{message}\n")),
            "{body}"
        );
    }
    for body in [
        serde_json::json!({}),
        serde_json::json!({ "text": "hello", "volume": "loud" }),
    ] {
        assert_eq!(say(port, body.clone()).await.0, 400, "{body}");
    }
    assert!(!speaking(port).await, "nothing queued");
    shutdown.cancel();
}

#[tokio::test]
async fn health_and_loopback_guard() {
    let (port, shutdown) = start().await;
    let client = reqwest::Client::new();
    let base = format!("http://127.0.0.1:{port}");

    let health: serde_json::Value = client
        .get(format!("{base}/health"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(health["name"], "callbox");
    assert_eq!(health["state"], "idle");
    assert_eq!(health["speaking"], false);
    assert_eq!(health["voice"], "charles");
    assert_eq!(health.get("speed"), None, "Pocket speaks at one pace");
    assert_eq!(health["vocabulary_terms"], 0);
    assert_eq!(health["vocabulary_pronunciations"], 0);
    assert_eq!(health["hosts"], serde_json::json!([]), "no agent connected");
    assert_eq!(health["port"], port, "where the level is too");

    let r = client
        .get(format!("{base}/health"))
        .header("Origin", "http://evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    let r = client
        .get(format!("{base}/health"))
        .header("Host", "evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);

    assert!(matches!(mcp::probe(port).await, Probe::Running(_)));
    client
        .post(format!("{base}/shutdown"))
        .send()
        .await
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(mcp::probe(port).await, Probe::Free);
    shutdown.cancel();
}

/// Every route the loopback guard protects, paired with a method that
/// reaches its handler rather than a 405 from routing alone.
const ROUTES: [(&str, &str); 8] = [
    ("GET", "/health"),
    ("GET", "/level"),
    ("GET", "/words"),
    ("POST", "/say"),
    ("POST", "/mute"),
    ("POST", "/unmute"),
    ("POST", "/mcp"),
    ("POST", "/shutdown"),
];

/// Sends `method` to `path` on the server at `port`, with `host` as the
/// Host header when given: the status. Always connects to 127.0.0.1, as a
/// DNS-rebound browser request would, whatever `host` claims.
async fn host_request(port: u16, method: &str, path: &str, host: Option<&str>) -> u16 {
    let method: reqwest::Method = method.parse().unwrap();
    let mut request =
        reqwest::Client::new().request(method, format!("http://127.0.0.1:{port}{path}"));
    if let Some(host) = host {
        request = request.header(reqwest::header::HOST, host);
    }
    request.send().await.unwrap().status().as_u16()
}

#[tokio::test]
async fn a_rebound_host_is_refused_on_every_route() {
    let (port, shutdown) = start().await;
    let evil = format!("evil.example:{port}");
    for (method, path) in ROUTES {
        assert_eq!(
            host_request(port, method, path, Some(&evil)).await,
            403,
            "{method} {path}"
        );
    }
    // A bare domain, no port, is refused too.
    for (method, path) in ROUTES {
        assert_eq!(
            host_request(port, method, path, Some("evil.example")).await,
            403,
            "{method} {path}"
        );
    }
    shutdown.cancel();
}

#[tokio::test]
async fn localhost_and_the_loopback_addresses_are_accepted_on_every_route() {
    let (port, shutdown) = start().await;
    for (method, path) in ROUTES {
        if path == "/shutdown" {
            continue; // exercised last below: it stops the server.
        }
        for host in [
            format!("127.0.0.1:{port}"),
            format!("localhost:{port}"),
            format!("[::1]:{port}"),
        ] {
            assert_ne!(
                host_request(port, method, path, Some(&host)).await,
                403,
                "{method} {path} via Host {host}"
            );
        }
    }
    assert_eq!(
        host_request(
            port,
            "POST",
            "/shutdown",
            Some(&format!("localhost:{port}"))
        )
        .await,
        200
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(mcp::probe(port).await, Probe::Free);
    shutdown.cancel();
}

/// Every route requires the TCP peer to be a process of this user; the
/// test process, which sends every request here, is its own proof that
/// one is never refused.
#[tokio::test]
async fn a_request_from_this_process_is_never_refused_as_a_foreign_peer() {
    let (port, shutdown) = start().await;
    for (method, path) in ROUTES {
        if path == "/shutdown" {
            continue; // exercised last below: it stops the server.
        }
        assert_ne!(
            host_request(port, method, path, None).await,
            403,
            "{method} {path}"
        );
    }
    assert_eq!(host_request(port, "POST", "/shutdown", None).await, 200);
    shutdown.cancel();
}

/// An address of this machine's that is not loopback, if it has one: the
/// one it would reach another network from. Nothing is sent to find it.
fn lan_address() -> Option<std::net::IpAddr> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

/// A peer that is not loopback is refused, even this process: another
/// account can connect from such an address, on a port that a client of
/// this user is using. Started or still starting.
#[tokio::test]
async fn a_peer_that_is_not_loopback_is_refused() {
    let Some(lan) = lan_address() else {
        return;
    };
    let client = reqwest::Client::builder()
        .local_address(lan)
        .build()
        .unwrap();
    let (started, shutdown) = start().await;
    let starting = start_starting().await;
    for port in [started, starting.port] {
        let sent = client
            .get(format!("http://127.0.0.1:{port}/health"))
            .send()
            .await;
        let response = match sent {
            Ok(response) => response,
            // Windows lets no other address of this machine's reach
            // 127.0.0.1 ("the requested address is not valid in its
            // context"), so no such peer gets as far as say there.
            Err(e) if cfg!(windows) && e.is_connect() => continue,
            Err(e) => panic!("{e}"),
        };
        assert_eq!(response.status(), 403);
        assert_eq!(
            response.text().await.unwrap(),
            "local clients of this user only\n"
        );
    }
    shutdown.cancel();
    starting.shutdown.cancel();
}

/// Sends a raw HTTP/1.1 request over `path` with no Host header at all,
/// which no library used elsewhere in these tests will do on its own: the
/// status line say replies with.
async fn request_without_host(port: u16, path: &str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    stream
        .write_all(format!("GET {path} HTTP/1.1\r\nConnection: close\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).await.unwrap();
    String::from_utf8_lossy(&response)
        .lines()
        .next()
        .unwrap_or_default()
        .to_string()
}

#[tokio::test]
async fn a_missing_host_is_refused() {
    let (port, shutdown) = start().await;
    let status_line = request_without_host(port, "/health").await;
    assert!(status_line.contains("403"), "{status_line}");
    shutdown.cancel();
}

/// A real client naming the server by `localhost` rather than
/// `127.0.0.1`, as callbox never asks agents to, still gets in.
#[tokio::test]
async fn mcp_initialize_works_over_the_localhost_host() {
    let (port, shutdown) = start().await;
    let transport = StreamableHttpClientTransport::from_uri(format!("http://localhost:{port}/mcp"));
    let client = ().serve(transport).await.unwrap();
    assert!(client.peer_info().is_some());

    client.cancel().await.unwrap();
    shutdown.cancel();
}

/// A daemon still starting, as `callbox run speech` serves one while it
/// downloads and loads its models, on a free port: its speech waits on
/// `pending` for the engine, and `startup` says how far the models have
/// got.
struct Starting {
    port: u16,
    startup: mcp::Startup,
    pending: Arc<Pending>,
    speech: Arc<Speech>,
    shutdown: CancellationToken,
}

async fn start_starting() -> Starting {
    let listener = mcp::bind(0).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let config = Config {
        port,
        ..Config::default()
    };
    let pending = Arc::new(Pending::default());
    let speech = Arc::new(Speech::new(
        pending.clone(),
        Arc::new(NullOutput::new()),
        600,
        config.voice,
    ));
    let projects = Arc::new(Projects::new(&config, None, |_| None));
    let startup = mcp::Startup::default();
    let shutdown = CancellationToken::new();
    let router = mcp::router(
        speech.clone(),
        say::agents::AgentHosts::default(),
        projects,
        &config,
        startup.clone(),
        Feeds::default(),
        shutdown.clone(),
    );
    tokio::spawn(mcp::serve(listener, router, shutdown.clone()));
    Starting {
        port,
        startup,
        pending,
        speech,
        shutdown,
    }
}

/// An agent that connects while say starts keeps it for its session.
/// `/health` says how far the models have got. While one downloads, which
/// takes minutes, `say` says so and the agent carries on in writing;
/// while they load, which takes seconds, what it says plays once they
/// have.
#[tokio::test]
async fn a_starting_daemon_says_how_far_it_has_got_and_speaks_once_the_models_are_loaded() {
    let Starting {
        port,
        startup,
        pending,
        speech,
        shutdown,
    } = start_starting().await;
    let starting = health(port).await;
    assert_eq!(starting["name"], "callbox");
    assert_eq!(starting["state"], "starting");
    assert_eq!(starting["pid"], std::process::id());
    assert_eq!(starting["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(starting.get("downloading"), None, "{starting}");

    startup.downloading("Pocket TTS, English", 300 << 20, Some(547 << 20));
    assert_eq!(
        health(port).await["downloading"],
        serde_json::json!({ "model": "Pocket TTS, English", "done": 300 << 20, "total": 547 << 20 })
    );
    let Probe::Running(probed) = mcp::probe(port).await else {
        panic!("a starting daemon is say, not a foreign service");
    };
    assert_eq!(
        mcp::starting(&probed).as_deref(),
        Some("downloading Pocket TTS, English (300 of 547 MB)")
    );

    let started = Instant::now();
    let transport = StreamableHttpClientTransport::from_uri(format!("http://127.0.0.1:{port}/mcp"));
    let client = ().serve(transport).await.unwrap();
    let tools = client.list_tools(None).await.unwrap();
    assert!(
        tools.tools.iter().any(|tool| tool.name == "say"),
        "{tools:?}"
    );
    let refused = client.call_tool(call("Right then.".into())).await.unwrap();
    assert_eq!(refused.is_error, Some(true), "{refused:?}");
    assert_eq!(
        refused.content[0].as_text().unwrap().text,
        "say is starting: downloading Pocket TTS, English (300 of 547 MB)"
    );
    let refused = reqwest::Client::new()
        .post(format!("http://127.0.0.1:{port}/say"))
        .json(&serde_json::json!({ "text": "hello" }))
        .send()
        .await
        .unwrap();
    assert_eq!(refused.status(), 503);
    assert_eq!(
        refused.text().await.unwrap(),
        "say is starting: downloading Pocket TTS, English (300 of 547 MB)\n"
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "nothing waits on a download"
    );

    startup.loading();
    let loading = health(port).await;
    assert_eq!(loading.get("downloading"), None, "{loading}");
    assert_eq!(
        mcp::starting(&loading).as_deref(),
        Some("loading the models")
    );
    let queued = client.call_tool(call("Right then.".into())).await.unwrap();
    assert_eq!(queued.content[0].as_text().unwrap().text, "Queued.");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(speech.speaking(), "waiting for the engine, not dropped");

    let tts = Arc::new(say::engine::RecordingTts::default());
    pending.set(tts.clone());
    startup.ready();
    wait_until_quiet(&speech).await;
    assert_eq!(tts.texts(), ["Right then."]);
    let ready = health(port).await;
    assert_eq!(ready["state"], "idle", "{ready}");
    assert_eq!(mcp::starting(&ready), None);
    client.cancel().await.unwrap();
    shutdown.cancel();
}

#[tokio::test]
async fn a_starting_daemon_keeps_the_loopback_guard() {
    let Starting { port, shutdown, .. } = start_starting().await;
    let evil = format!("evil.example:{port}");
    for (method, path) in ROUTES {
        assert_eq!(
            host_request(port, method, path, Some(&evil)).await,
            403,
            "{method} {path}"
        );
    }
    let r = reqwest::Client::new()
        .get(format!("http://127.0.0.1:{port}/health"))
        .header("Origin", "http://evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 403);
    assert!(request_without_host(port, "/health").await.contains("403"));
    shutdown.cancel();
}

#[tokio::test]
async fn a_starting_daemon_stops_on_shutdown() {
    let Starting { port, shutdown, .. } = start_starting().await;
    let r = reqwest::Client::new()
        .post(format!("http://127.0.0.1:{port}/shutdown"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert!(
        shutdown.is_cancelled(),
        "so `callbox run speech` stops downloading"
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(mcp::probe(port).await, Probe::Free);
}

#[tokio::test]
async fn probe_distinguishes_free_and_foreign() {
    assert_eq!(mcp::probe(1).await, Probe::Free);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = axum::Router::new().route(
        "/health",
        axum::routing::get(|| async { axum::Json(serde_json::json!({ "name": "other" })) }),
    );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    assert_eq!(mcp::probe(port).await, Probe::Foreign);
}
