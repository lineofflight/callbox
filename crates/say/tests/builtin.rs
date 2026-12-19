//! The built-in vocabulary (`listen::builtin`), measured: Pocket says
//! each name in two sentences and three voices, and Parakeet Ultra hears
//! them as a dictation is heard, with the names and without. Ordinary
//! sentences, words near the names among them, stay as heard without
//! them. They need the Pocket packs and Ultra, and fetch nothing:
//! `cargo test --release -p say --test builtin -- --ignored --nocapture`.
#![cfg(target_os = "macos")]

mod common;

use crate::common::pocket;
use listen::builtin::TERMS;
use listen::engine::ultra::{self, Ultra};
use listen::engine::{self, Recognizer, SAMPLE_RATE as HEARS};
use listen::text::TextFilter;
use listen::vocabulary::Vocabulary;
use say::engine::Tts;
use say::language::Language;
use say::tts::pocket::{Pocket, SAMPLE_RATE};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Each name, in sentences spelled as Pocket says it right.
#[rustfmt::skip]
const SAID: &[(&str, &str)] = &[
    ("OpenClaw", "Is open claw still running on that box?"),
    ("OpenClaw", "Somebody wrote a skill for open claw that does it."),
    ("Fable", "Use Fable for the review and the other one for the code."),
    ("Fable", "How much slower is Fable on this task?"),
    ("Copilot", "We pay for co-pilot but nobody uses it."),
    ("Copilot", "Did co-pilot write this line?"),
    ("Claude", "Add the server to Claude Desktop as well."),
    ("Claude", "It works in Claude Desktop but not on the web."),
    ("evals", "How long do the evals take now?"),
    ("evals", "Write three more evals for the edge cases."),
    ("Karpathy", "Watch the Karpathy video on tokens first."),
    ("Karpathy", "That's how Karpathy explained it."),
    ("Antigravity", "Does it work in Antigravity as well?"),
    ("Antigravity", "Add the plugin to Antigravity and try again."),
    ("worktrees", "Delete the work trees we don't need anymore."),
    ("worktrees", "Clean up the old work trees when it's merged."),
    ("SWE-bench", "The new one tops swee bench by two points."),
    ("SWE-bench", "Nobody trusts swee bench anymore."),
    ("Pydantic", "The tool arguments are Pydantic models."),
    ("Pydantic", "Why does Pydantic reject this field?"),
    ("Amodei", "Dario Amodei said it on stage."),
    ("Amodei", "What did Amodei say about the timeline?"),
    ("worktree", "Put the second agent in its own work tree please."),
    ("worktree", "Which work tree is that change in?"),
    ("Devin", "Is Devin cheaper than a contractor?"),
    ("Devin", "Let Devin fix the flaky test."),
    ("ElevenLabs", "Is eleven labs better than what we have?"),
    ("ElevenLabs", "Use the eleven labs voice for the demo."),
    ("npx", "Start the server with N P X instead."),
    ("npx", "Does N P X download it every time?"),
    ("GPT-OSS", "Run G P T O S S on the laptop."),
    ("GPT-OSS", "Is G P T O S S good at tools?"),
    ("Sutskever", "What is Sutskever working on now?"),
    ("Sutskever", "I read the Sutskever interview twice."),
    ("pgvector", "Do we need P G vector or is plain search enough?"),
    ("pgvector", "Turn on P G vector in the staging database."),
    ("ComfyUI", "Is there a comfy U I node for that?"),
    ("ComfyUI", "Export the workflow from comfy U I first."),
    ("Terminal-Bench", "Run terminal bench on both models tonight."),
    ("Terminal-Bench", "The scores on terminal bench barely moved."),
    ("ClawHub", "I found the skill on claw hub last night."),
    ("ClawHub", "Is claw hub safe to install from?"),
    ("CrewAI", "Is crew A I still maintained?"),
    ("CrewAI", "Port the crew A I example to ours."),
    ("promptfoo", "Add a prompt foo case for that reply."),
    ("promptfoo", "Does prompt foo run in the pipeline?"),
    ("iTerm", "Does the shortcut work in eye term too?"),
    ("iTerm", "Open a split in eye term for the log."),
    ("WezTerm", "Is wez term faster on Linux?"),
    ("WezTerm", "Make the font bigger in wez term please."),
    ("Alacritty", "Does ala-critty have tabs yet?"),
    ("Alacritty", "Copy my colours over to ala-critty please."),
    ("DSPy", "Would D S pie help with this prompt?"),
    ("DSPy", "Rewrite it with D S pie and compare."),
    ("LlamaIndex", "Is lama index simpler than that?"),
    ("LlamaIndex", "Take lama index out of the project."),
    ("Claude Code", "Start Claude Code in the other folder."),
    ("Claude Code", "Does Claude Code read that file on its own?"),
    ("xAI", "Who left X A I this week?"),
    ("xAI", "Get a key from X A I and try it."),
    ("Qwen", "Does kwen handle tool calls?"),
    ("Qwen", "Try kwen for the cheap steps."),
    ("GenAI", "The gen A I budget went up again."),
    ("GenAI", "Is that a gen A I feature?"),
    ("Ollama", "Is Ollama using the graphics card?"),
    ("Ollama", "Pull the model with Ollama first."),
    ("Tailscale", "Is tail scale up on the server?"),
    ("Tailscale", "Give the box a tail scale address."),
    ("Moltbook", "Did you see that thread on molt book yesterday?"),
    ("Moltbook", "Is molt book all bots by now?"),
    ("Neovim", "Open it in neo vim on the server."),
    ("Neovim", "My neo vim setup is in the dotfiles."),
    ("vLLM", "Does V L L M batch those requests?"),
    ("vLLM", "Restart V L L M with a longer context."),
    ("AGENTS.md", "Does agents M D mention the tests?"),
    ("AGENTS.md", "Read agents M D before you start."),
    ("llama.cpp", "Does lama C P P support this model yet?"),
    ("llama.cpp", "The lama C P P server is listening on that port."),
    ("CLAUDE.md", "Does Claude M D mention the tests?"),
    ("CLAUDE.md", "Read Claude M D before you start."),
    ("Ghostty", "Does ghosty support images?"),
    ("Ghostty", "Change the ghosty theme to the dark one."),
    ("Cerebras", "Is Cerebras faster for this model?"),
    ("Cerebras", "Get a key from Cerebras and try it."),
    ("Replit", "Is it hosted on Replit too?"),
    ("Replit", "The Replit agent deleted the table."),
    ("LangGraph", "Do we need lang graph for two steps?"),
    ("LangGraph", "Draw the lang graph flow for me."),
    ("subagents", "How many sub-agents are running?"),
    ("subagents", "Use sub-agents for the search."),
    ("LangChain", "Please don't add lang chain for this."),
    ("LangChain", "The lang chain docs changed again."),
    ("CoreWeave", "We rent the cards from core weave now."),
    ("CoreWeave", "Is core weave cheaper this month?"),
    ("TurboQuant", "Does turbo quant help with long context?"),
    ("TurboQuant", "Try turbo quant on the small model."),
    ("Unsloth", "Does Unsloth run on a Mac?"),
    ("Unsloth", "Get the Unsloth version of the weights."),
    ("SKILL.md", "Does skill M D mention the tests?"),
    ("SKILL.md", "Read skill M D before you start."),
    ("GraphRAG", "Would graph rag help here?"),
    ("GraphRAG", "We tried graph rag on the docs."),
    ("CodeRabbit", "What did code rabbit say about it?"),
    ("CodeRabbit", "Turn code rabbit off for this repository."),
    ("NanoClaw", "Is nano claw smaller than the other one?"),
    ("NanoClaw", "I left nano claw running on the old laptop."),
    ("subagent", "Give the sub-agent a smaller model."),
    ("subagent", "What did the sub-agent find?"),
    ("DeepSeek", "Is deep seek cheaper than the one we use now?"),
    ("DeepSeek", "Switch the summaries over to deep seek and compare them."),
    ("Polymarket", "Somebody on polymarket already bet on this."),
    ("Polymarket", "Can you pull the prices from polymarket every hour?"),
    ("DeepMind", "He spent three years at deep mind before this."),
    ("DeepMind", "There's a new post from deep mind about weather."),
    ("tmux", "Open a new tee mux window and tail the log."),
    ("tmux", "Does this work inside tee mux as well?"),
    ("NixOS", "My laptop has been on nix O S since the spring."),
    ("NixOS", "Write me a nix O S module for the daemon."),
    ("SwiftUI", "Can we do that in swift U I without a hack?"),
    ("SwiftUI", "The list is slow because swift U I redraws all of it."),
    ("GrapheneOS", "Does the app run on graphene O S yet?"),
    ("GrapheneOS", "I put graphene O S on my old phone."),
    ("ByteDance", "Who at bite dance wrote that paper?"),
    ("ByteDance", "It's a new video model by bite dance."),
    ("Vercel", "Check the ver-sell logs for that error."),
    ("Vercel", "Is it cheaper to leave ver-sell?"),
    ("FFmpeg", "Does F F mpeg read that format?"),
    ("FFmpeg", "Run F F mpeg on every file in the folder."),
    ("Atlassian", "Log in to at-lassian and find the ticket."),
    ("Atlassian", "Is at-lassian down again?"),
    ("OCaml", "Is there an oh camel version of this library?"),
    ("OCaml", "I learned oh camel at university."),
    ("NotebookLM", "Ask notebook L M to summarise the meeting notes."),
    ("NotebookLM", "I made a podcast with notebook L M for the drive."),
    ("Nemotron", "How does nemo-tron compare on long prompts?"),
    ("Nemotron", "Download nemo-tron and run the tests again."),
    ("RocksDB", "Why is rocks D B using so much memory?"),
    ("RocksDB", "Swap rocks D B for something simpler."),
    ("DynamoDB", "Read it from dynamo D B and cache it."),
    ("DynamoDB", "Is dynamo D B really the right choice here?"),
    ("HubSpot", "Send the new leads to hub spot."),
    ("HubSpot", "Does hub spot have a limit on requests?"),
    ("PlanetScale", "We moved from planet scale to our own server."),
    ("PlanetScale", "Is planet scale still free for small projects?"),
    ("MinIO", "Run min I O next to the database."),
    ("MinIO", "Can min I O replace the bucket we pay for?"),
    ("gRPC", "Do we really need G R P C for this?"),
    ("gRPC", "Add a G R P C endpoint next to the old one."),
    ("CachyOS", "Is cashy O S any faster for games?"),
    ("CachyOS", "I replaced Windows with cashy O S on that one."),
    ("Netlify", "Deploy the site to net-liffy when it's merged."),
    ("Netlify", "The form on net-liffy stopped sending mail."),
    ("Dependabot", "Turn off dependa-bot for that repository."),
    ("Dependabot", "There are nine open pull requests from dependa-bot."),
    ("KiCad", "Can you export the board from key-cad?"),
    ("KiCad", "I'm learning key-cad to make a keyboard."),
    ("Valkey", "Is val-key a drop in replacement?"),
    ("Valkey", "Start val-key before you run the tests."),
    ("ngrok", "Open a tunnel with en-grok and send me the link."),
    ("ngrok", "Is en-grok still running?"),
    ("Protobuf", "Add a field to the proto buff schema."),
    ("Protobuf", "Is proto buff smaller than the text version?"),
    ("Heroku", "Remember when everyone used heroku for this?"),
    ("Heroku", "Is heroku still around?"),
];

/// Ordinary words, most of them those whose letters or sounds are near
/// enough a name to be scored as it.
#[rustfmt::skip]
const ORDINARY: &[&str] = &[
    "The suite now runs in 42 seconds, down from 3 minutes.",
    "Run the whole suite again and tell me how long it took.",
    "The test suite is quite slow on that site.",
    "The slate is clean, so split the list into two lists.",
    "The main menu has too many items, so move mine to the end.",
    "How many minutes does the main job mean to take?",
    "A man and a woman walked to the moon, or so many people say.",
    "Check the cache, then check the keys, and close the case.",
    "In that case, guess which cases cause the crash.",
    "The cache is stale, which is why the checks fail.",
    "Which keys do you use, and which goes first?",
    "The cookies are kept in the cache as long as the session.",
    "Get the code, cut the bad part, and keep the good one.",
    "Is that a good guide to git, or should I get another?",
    "Quit the app, quote the path, and check it out again.",
    "The kid could not get the gate to shut.",
    "Make the block public and check the value again.",
    "Place the black block on top of the other block.",
    "I walked through the village and talked to the police.",
    "The policy blocks every value that is blank.",
    "The deployment is documented, but the payment failed.",
    "The demand for that document determined the date.",
    "What depends on the database, and what does not?",
    "Type in the command and then tap into the second field.",
    "Keep the point in mind for the moment.",
    "Notify me when the build is done.",
    "Not life or death, but I need to notify the team.",
    "The hero of the story lives in a hierarchy of heroes.",
    "It also stalls, and it always illustrates the issue.",
    "It's an illusion, but the outline is at least clear.",
    "Read the notebook, you will not become bored.",
    "The notebook has a note about the notebook's own format.",
    "The meeting is about voting, not about putting it off.",
    "Stop biting your nails and start betting on it.",
    "The modern one is in the northern part of town.",
    "It does not matter, no return value is needed.",
    "The request is registered, but the rest of the requests fail.",
    "The register rocks back when the racks stop.",
    "Is the prototype portable, or part of something bigger?",
    "Most of it is proper, but the buffer is a proto type.",
    "The dynamic table took some time to build.",
    "The vessel carries a parcel, and the verses are verbal.",
    "The kernel parcels out the work, very well in fact.",
    "Very cool, that was very close to the edge.",
    "The shift to the left is soft and swift.",
    "Shifted by one, the shaft should be safe.",
    "The graphics in the gardens were drawn by Germans.",
    "The graph has no axis, and the graphs have no legend.",
    "The wings of the plane shook, and Nixon looked out.",
    "No cause was found when the guys next door looked.",
    "The market for that is small, but my market is bigger.",
    "I'm happiest when both halves have the same shape.",
    "The spots on the hub cap have to be scrubbed.",
    "The dependent job is the defendant in this story.",
    "You can depend on it, but don't depend about the dates.",
    "Plan the scale of the plant before you plant it.",
    "The plane's scale is wrong on the plan.",
    "In general, I agree, and in Greek it means the same.",
    "Keep seeing if the app takes such a long time.",
    "Deep down I seek a quiet place by the sea.",
    "He can tell a camel from a llama, O'Connell said.",
    "He is the most dependable person on the team.",
    "We want this to work at planet scale one day.",
    "The Valkyrie is my favourite part of the opera.",
    "I asked the same thing in Grok and got a worse answer.",
    "The vessel left the harbour before noon.",
    "That rule is universal, so versal is not a word you need.",
    "It's a deep sea creature with no eyes.",
    "She has a deep mind and a quick tongue.",
    "The market for poly bags is small.",
    "We rode a camel along the beach, and oh, camel milk is good.",
    "Nick's house is at the end of the road.",
    "They bite, dance and sing at that party.",
    "The dynamo on my bike stopped working.",
    "That spot is the hub of the whole town.",
    "Net life of the battery is about two years.",
    "The key card opens the side door.",
    "The cloud is getting darker over the hills.",
    "We moved everything to the cloud last year.",
    "Is the cloud cheaper than our own machines?",
    "Store the backups in the cloud, not on my desk.",
    "The cloud code lives in another repository.",
    "Open the cloud desktop and log in again.",
    "The cat clawed the code off the sofa.",
    "The crowd was loud, but the clouds were quiet.",
    "The house looked ghostly in the moonlight.",
    "He gave me a ghostly smile and left.",
    "The herder led his goats down the hill.",
    "A herder and a shepherd share the same meadow.",
    "Move the cursor to the end of the line.",
    "The cursor blinks too fast for me.",
    "The wood will warp if you leave it in the rain.",
    "Warp the image a little to the left.",
    "The kitty sat on the keyboard again.",
    "Put five euros in the kitty for the milk.",
    "The list goes from a to zed.",
    "Zed is the last letter in British English.",
    "Write me a haiku about the autumn rain.",
    "She read a haiku at the wedding.",
    "The fable of the fox and the grapes is short.",
    "It's an old fable about a tortoise and a hare.",
    "The co-pilot landed the plane in the fog.",
    "The pilot and the co-pilot had the same lunch.",
    "Gravity pulls the water down the pipe.",
    "The client wants the report by Friday.",
    "Every client gets the same email.",
    "Does the client know that we decline?",
    "The numbers decline, then climb in the spring.",
    "Clean the line before you paint it.",
    "We drove through Devon and Cornwall in June.",
    "The weather in Devon was lovely.",
    "The devil is in the details, even so.",
    "Don't be so pedantic about the commas.",
    "A pedantic reader will notice that.",
    "Mind your manners at the table.",
    "The menus and the manuals are in the drawer.",
    "Open the code and read the first function.",
    "The open code review is still waiting for you.",
    "The open claw of the crab was huge.",
    "The work trees do for the air is enormous.",
    "Work through the tree one branch at a time.",
    "The network tree is drawn from the root.",
    "The evil twin equals the good one in the end.",
    "The ovals on the wall are all different sizes.",
    "The eagles and the owls live in the same valley.",
    "The adults and the evenings were both too long.",
    "There are eleven labs in this building.",
    "The school has 11 labs and two libraries.",
    "We need a sweet bench for the garden.",
    "Sit on the bench by the swings.",
    "The bus waits at the terminal, by the bench.",
    "The crew are on the ship already.",
    "The crew and I had dinner together.",
    "Prompt food delivery matters to them.",
    "The prompt was too long, so the food went cold.",
    "The item in the middle is sold out.",
    "I turn left at the light every morning.",
    "The interim report is due in May.",
    "The western edge of the town is quiet.",
    "The long term plan and the short term plan differ.",
    "She accepted the job with alacrity.",
    "The electricity went out twice last night.",
    "Jason will send the files on Monday.",
    "Jason, can you read this out loud?",
    "The answer is in the JSON file.",
    "The synth I bought makes a strange hum.",
    "The index of the book lists every llama.",
    "The lama lives in a temple in the mountains.",
    "A llama and a goat stood in the field.",
    "The rabbit ate the code book's cover.",
    "That is a comfy chair, you should try it.",
    "The comfy sofa is in the other room.",
    "A vector has a length and a direction.",
    "The page vector is stored in the index.",
    "Kimmy is coming to dinner on Sunday.",
    "Give me a minute to find my keys.",
    "Tell Kim I said hello.",
    "The tail of the scale is out of balance.",
    "The scale of the tail surprised the biologist.",
    "The sub arrived late, and the agent was gone.",
    "The agents met the doctor at noon.",
    "The agents made a mess of the kitchen.",
    "The skill made all the difference.",
    "Her skills are mostly in design.",
    "The chain is the right length for the gate.",
    "Draw a line graph of the sales.",
    "The land is flat and the graph is too.",
    "The length of the chain is two metres.",
    "A model day for a walk in the park.",
    "Amar day trips are cheap in the summer.",
    "The car path is blocked by snow.",
    "Carpathian bears sleep through the winter.",
    "The light element is easy to replace.",
    "Use a light LLM for the small jobs.",
    "Little by little, the lights came on.",
    "The brass band played all the old songs.",
    "The cerebral part of the film was slow.",
    "The sloth hung from the tree all day.",
    "The turbo in that car is broken.",
    "Quantum physics is not my subject.",
    "The neon sign is next to the window.",
    "Can a small model replace it?",
    "The replies are in the other thread.",
    "The seed dance is part of the festival.",
    "The seeds and the ants were in the same box.",
    "The ultra marathon starts at six.",
    "Arena tickets go on sale tomorrow.",
    "The team sat down to read the code.",
    "Is it closed, or did you leave it open?",
    "Mr Klein sent the contract back.",
    "The quick answer is no.",
    "The queen spoke for ten minutes.",
    "Oh, llama milk is not a thing here.",
    "The box is open, so close it.",
    "The X on the map is an island.",
    "Copy a lot of it, and paste it here.",
    "A light LLM is enough for that.",
    "The genie gave him three wishes.",
    "The core of the wave hit the wall.",
    "We weave the core of the basket first.",
    "Draw the graph on a rag, if you must.",
    "I think OpenAI changed the prices again.",
    "The skill is listed at the end of the page.",
    "Ask the agents at the desk for a map.",
    "The doctor is an M D from Boston.",
    "Claude can read the log and fix it.",
    "The JSON parser now handles empty arrays.",
    "Return an empty JSON object when nothing is found.",
    "Is the JSON valid, or did the last line get cut off?",
    "Write the result as JSON line by line.",
    "The table is stable now, so enable the index.",
    "Add a column to the table and label it.",
    "Is the cable plugged in, or is the port disabled?",
    "The compiler complains about the copied file.",
    "Copy it, then compile the whole thing again.",
    "Run npm install and then start the dev server.",
    "Is npm slower than the other one?",
    "I pushed it to the dev environment this morning.",
    "Define the variable before you divide by it.",
    "The driver and the device disagree about the version.",
    "Evaluate the expression and print the value.",
    "The event handler never fires on the second click.",
    "Call eval only if the input is trusted.",
    "There are seven events in the log, and eleven errors.",
    "Clone the repository and close the old window.",
    "The code could be cleaner, but the clock is ticking.",
    "The class loads the clause from the config.",
    "Included files are counted twice.",
    "The closure captures the loop variable.",
    "Put the search results in a vector of strings.",
    "The page victor wins the prize.",
    "The old GPT was slower than this one.",
    "Is the GPT answer in the log too?",
    "The whole team worked through the night on it.",
    "The work queue is empty, so the workers are idle.",
    "Walk the tree and print every node.",
    "Commit the work, then delete the branch.",
    "A deep copy of the list takes longer.",
    "The deep link opens the wrong page.",
    "I can't see the deep end of the pool.",
    "The crew ate all the food before noon.",
    "The promise resolves before the prompt appears.",
    "Press enter in the terminal and wait for the prompt.",
    "Open a terminal window and run the benchmark.",
    "The bench tests take four minutes.",
    "Every item has a title and a timestamp.",
    "What's the best term for this kind of error?",
    "The first term in the sum is zero.",
    "The sequel is worse than the first film.",
    "Open the clause and read the second part.",
    "The hub is closed on Mondays.",
    "The close button overlaps the title.",
    "Give the agents the same instructions as before.",
    "The agent said the build is green.",
    "The cloud function times out after a minute.",
    "Deploy it to the cloud when the tests pass.",
    "The cloud bill doubled in March.",
    "Which cloud do they use for storage?",
    "Claude, close the window and open the cloud console.",
    "The gravity of the bug became clear on Monday.",
    "The model is open, and the weights are free.",
    "The genre is hard to define.",
    "The car path file is missing from the docs.",
    "Generate the docs and check the links.",
    "The X axis is wrong on the second chart.",
    "The LLM decided to skip the tests.",
    "The skill file is out of date.",
    "Quit the app and open it again.",
    "The main menu opens on the wrong screen.",
    "The pie chart is pedantic about rounding.",
    "Merge it when the checks are green.",
    "The network drive is full again.",
    "I need a new VM for the tests.",
    "The VLM reads the screenshot first.",
    "Skip the scale step, and tail the log.",
    "Tail the log and scale the workers up.",
];

/// Voices none of the names were picked by.
const VOICES: [&str; 3] = ["mary", "george", "alba"];

/// How many of the 492 clips of `SAID` come out right with the names, as
/// last measured; 86 do without. Never loosened.
const RIGHT: usize = 462;

/// 80 ms, as the microphone delivers it.
const PIECE: usize = HEARS as usize * 80 / 1000;

/// How many voices and recognisers work through the sentences at once.
const WORKERS: usize = 8;

/// Each of `texts` said by each of `VOICES`, heard without the names and
/// with.
fn heard(texts: &[&str]) -> Vec<Vec<(String, String)>> {
    // One test at a time, as each takes every worker.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let next = AtomicUsize::new(0);
    let all = Mutex::new(vec![Vec::new(); texts.len()]);
    std::thread::scope(|s| {
        for _ in 0..WORKERS {
            s.spawn(|| {
                let pocket = pocket();
                let mut ear = ultra::load(&::common::paths::cache_dir(), true).unwrap();
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(text) = texts.get(i) else { break };
                    let clips = VOICES.iter().zip(1..);
                    let clips =
                        clips.map(|(voice, seed)| both(&pocket, &mut ear, text, voice, seed));
                    let clips = clips.collect();
                    all.lock().unwrap()[i] = clips;
                }
            });
        }
    });
    all.into_inner().unwrap()
}

/// `text` said by `voice`, heard without the names and with.
fn both(pocket: &Pocket, ear: &mut Ultra, text: &str, voice: &str, seed: u64) -> (String, String) {
    pocket.reseed(seed);
    let voice = say::voices::find(voice).unwrap();
    let pcm = pocket
        .synthesize_in(text, Language::English, voice)
        .unwrap()
        .samples;
    let samples = ::common::resample::resample(&pcm, SAMPLE_RATE, HEARS).unwrap();
    let plain = typed(ear, &samples, &Vocabulary::default());
    let with = Vocabulary::default().and_built_in(TERMS);
    (plain, typed(ear, &samples, &with))
}

/// `samples` heard as a dictation with `vocabulary`: heard again whole,
/// then through the text filter, as the session types it.
fn typed(ear: &mut Ultra, samples: &[f32], vocabulary: &Vocabulary) -> String {
    ear.bias(vocabulary);
    engine::transcribe(ear, samples, PIECE).unwrap();
    let again = ear.reread().unwrap().expect("heard again");
    let mut filter = TextFilter::new(vocabulary);
    let typed = filter.push(&again) + &filter.finish();
    typed.trim().to_string()
}

/// Whether `text` has `name`, as written, as words of its own.
fn has(text: &str, name: &str) -> bool {
    text.match_indices(name).any(|(at, _)| {
        let edge = |c: Option<char>| !c.is_some_and(char::is_alphanumeric);
        edge(text[..at].chars().next_back()) && edge(text[at + name.len()..].chars().next())
    })
}

#[test]
#[ignore = "needs the Pocket packs and Parakeet Ultra"]
fn the_names_are_typed_as_they_are_written() {
    for term in TERMS {
        let name = term.split(':').next().unwrap();
        assert!(SAID.iter().any(|(n, _)| *n == name), "{name} is never said");
    }
    let sentences: Vec<&str> = SAID.iter().map(|(_, s)| *s).collect();
    let (mut before, mut after, mut clips) = (0, 0, 0);
    for ((name, _), heard) in SAID.iter().zip(heard(&sentences)) {
        for (plain, typed) in heard {
            clips += 1;
            before += usize::from(has(&plain, name));
            after += usize::from(has(&typed, name));
            if !has(&typed, name) {
                println!("{name}: {typed}");
            }
        }
    }
    println!("{before} of {clips} right without the names, {after} with");
    assert!(after >= RIGHT, "{after} of {clips} right, {RIGHT} before");
}

#[test]
#[ignore = "needs the Pocket packs and Parakeet Ultra"]
fn ordinary_words_stay_as_heard_without_the_names() {
    let mut changed = Vec::new();
    for (plain, typed) in heard(ORDINARY).into_iter().flatten() {
        if typed != plain {
            changed.push(format!("{plain:?} as {typed:?}"));
        }
    }
    println!("{} clips", ORDINARY.len() * VOICES.len());
    assert!(changed.is_empty(), "{changed:#?}");
}
