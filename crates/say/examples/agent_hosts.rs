//! Diagnostic: which apps would host an agent running as each given pid,
//! resolved the way the daemon does it, and what say knows of each
//! process on the way up. Given no pid it takes its own, so the host it
//! names is the terminal it was run in. It then asks whose its own
//! connections are, as the daemon asks of an agent's, and whose those of
//! children that connect the moment they start. Changes nothing.
//!
//!     cargo run --example agent_hosts -- $(pgrep -x agy) $(pgrep -x claude)
use say::agents::{self, Pid, Procs};
use std::io::Read;
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::time::Instant;

/// How many children `children` starts.
const CHILDREN: usize = 20;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1).peekable();
    // What `children` runs: a client that connects before anything else,
    // and stays until the parent has looked and hangs up.
    if args.next_if(|arg| arg == "--connect").is_some() {
        let to = args.next().unwrap_or_default();
        let _ = TcpStream::connect(to)?.read(&mut [0]);
        return Ok(());
    }
    // On Windows, at this level, `app` logs each window it weighs, and
    // `peer_pid` when a process started and when its connection began.
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(std::io::stderr)
        .init();

    let started = Instant::now();
    let procs = agents::os::processes();
    eprintln!("{} processes in {:?}", procs.len(), started.elapsed());
    let mut pids = args
        .map(|arg| arg.parse())
        .collect::<Result<Vec<Pid>, _>>()?;
    if pids.is_empty() {
        pids.push(Pid::try_from(std::process::id())?);
    }
    for pid in pids {
        let name = agents::os::command_name(pid)
            .or_else(|| procs.get(&pid).map(|p| p.name.clone()))
            .unwrap_or_else(|| "?".into());
        let started = Instant::now();
        let hosting = agents::resolve(&procs, agents::os::app, pid);
        println!(
            "{pid} {name}: hosts {:?} via {:?} ({:?})",
            hosting.hosts,
            hosting.via,
            started.elapsed()
        );
        println!("  works in {:?}", agents::os::cwd(pid));
        climb(&procs, pid);
    }
    own()?;
    children()
}

/// Every process from `pid` up, as `resolve` climbs them.
fn climb(procs: &Procs, mut pid: Pid) {
    for _ in 0..64 {
        let Some(proc) = procs.get(&pid) else {
            break;
        };
        let app = agents::os::app(pid);
        println!(
            "  {pid} {}: started {:?}, app {app:?}",
            proc.name, proc.started
        );
        #[cfg(windows)]
        println!("    image {:?}", agents::os::app_id(pid));
        if proc.ppid <= 1 {
            break;
        }
        pid = proc.ppid;
    }
}

/// Opens a connection to itself over IPv4, then IPv6, and asks whose
/// each is: this process's.
fn own() -> anyhow::Result<()> {
    let me = Pid::try_from(std::process::id())?;
    for address in ["127.0.0.1:0", "[::1]:0"] {
        let Ok(server) = TcpListener::bind(address) else {
            println!("{address}: nothing can listen there");
            continue;
        };
        let to = server.local_addr()?;
        let _client = TcpStream::connect(to)?;
        let (_accepted, from) = server.accept()?;
        let found = agents::os::peer_pid(from, to, &[]);
        let verdict = if found == Some(me) { "right" } else { "WRONG" };
        println!("{from} to {to} is this process's: found {found:?}, {verdict}");
    }
    Ok(())
}

/// Starts copies of itself that connect as their first act, and asks
/// whose each connection is: the child's, however soon after it started.
fn children() -> anyhow::Result<()> {
    let server = TcpListener::bind("127.0.0.1:0")?;
    let to = server.local_addr()?;
    let exe = std::env::current_exe()?;
    let mut right = 0;
    for _ in 0..CHILDREN {
        let mut child = Command::new(&exe)
            .args(["--connect", &to.to_string()])
            .spawn()?;
        let (accepted, from) = server.accept()?;
        let found = agents::os::peer_pid(from, to, &[]);
        if found == Pid::try_from(child.id()).ok() {
            right += 1;
        } else {
            println!("child {}: found {found:?}, WRONG", child.id());
        }
        drop(accepted);
        child.wait()?;
    }
    println!("{right} of {CHILDREN} children that connected as they started were found");
    Ok(())
}
