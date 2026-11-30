//! Windows' answers for `agents::os`. What Windows is asked sits in `sys`,
//! a thin shell; what its answers mean is decided by plain functions over
//! plain structs, which the tests run on any system.

use super::{Pid, Procs};
use crate::agents::Proc;
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
#[cfg(windows)]
use std::path::PathBuf;

/// Every process in a Toolhelp snapshot, which needs no privileges. A
/// start does: it is known for the processes say may query, this user's
/// as a rule, and the chain from a shell up to its terminal holds only
/// between two of those.
#[cfg(windows)]
pub(super) fn processes() -> Procs {
    table(&sys::snapshot())
}

/// The path of the image `pid` runs, as `image_id` writes one.
#[cfg(windows)]
pub(super) fn app_id(pid: Pid) -> Option<String> {
    let path = sys::image(u32::try_from(pid).ok()?)?;
    Some(image_id(&path))
}

/// `app_id` of the app `pid` is seen in: its own, if it has a window that
/// makes it an app, or that of the terminal whose window owns its
/// console's, as `seen_in` tells. Never the shell's: Explorer draws the
/// desktop and the taskbar and starts most of what runs, so it would host
/// every agent whose terminal is not above it.
#[cfg(windows)]
pub(super) fn app(pid: Pid) -> Option<String> {
    let seen = sys::seen_in(u32::try_from(pid).ok()?)?;
    let id = app_id(Pid::try_from(seen).ok()?)?;
    let shell = sys::shell().and_then(sys::image);
    let shell = shell.as_deref().map(image_id);
    (!is_shell(&id, shell.as_deref())).then_some(id)
}

/// The name `pid` was started as, from the command line it keeps in its
/// own memory. This user's processes only.
#[cfg(windows)]
pub(super) fn command_name(pid: Pid) -> Option<String> {
    let line = sys::parameter(u32::try_from(pid).ok()?, |layout| layout.command_line)?;
    started_as(&line)
}

/// The directory `pid` works in, which it keeps in its own memory too.
/// This user's processes only.
#[cfg(windows)]
pub(super) fn cwd(pid: Pid) -> Option<PathBuf> {
    let text = sys::parameter(u32::try_from(pid).ok()?, |layout| layout.cwd)?;
    directory(&text).map(PathBuf::from)
}

/// The process that opened the connection, which Windows' table of them
/// names for each: so `likely` has nothing to speed up. It counts only if
/// it runs as this user, as every route's gate needs, and was running
/// when the connection began: the table names a process by a pid that,
/// once the process is gone, becomes another's. A connection opened by one
/// process and used by another that outlives it is therefore nobody's.
#[cfg(windows)]
pub(super) fn peer_pid(peer: SocketAddr, server: SocketAddr, _likely: &[Pid]) -> Option<Pid> {
    let (pid, created) = owner(&sys::connections(), peer, server)?;
    if !sys::mine_since(pid, created) {
        tracing::debug!(
            "pid {pid} has the connection from {peer}, but is another user's or started after it began"
        );
        return None;
    }
    Pid::try_from(pid).ok()
}

/// A process as a snapshot lists it, and when it started, in 100 ns since
/// 1601, if Windows lets say ask.
struct Seen {
    pid: u32,
    ppid: u32,
    exe: String,
    started: Option<u64>,
}

/// The process table a snapshot makes: each process under its short name,
/// with the parent to believe and its start in microseconds.
fn table(seen: &[Seen]) -> Procs {
    let starts: HashMap<u32, Option<u64>> = seen.iter().map(|p| (p.pid, p.started)).collect();
    seen.iter()
        .filter_map(|p| {
            let pid = Pid::try_from(p.pid).ok().filter(|&pid| pid > 0)?;
            let proc = Proc {
                ppid: parent(p.ppid, starts.get(&p.ppid).copied().flatten(), p.started),
                name: name(&p.exe),
                started: p.started.map(|ticks| ticks / 10),
            };
            Some((pid, proc))
        })
        .collect()
}

/// A process's short name: its image's file name in lower case, since
/// Windows' file names ignore case, without `.exe`.
fn name(exe: &str) -> String {
    let name = exe.to_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_string()
}

/// The parent to believe of a process that names `ppid` as its own, from
/// when each of the two started. Windows never gives a process a new
/// parent, and hands a dead one's pid to a process that starts later: so a
/// parent that started after its child is a stranger, and the child has
/// none (0). Nor has it one when either start is unknown.
fn parent(ppid: u32, parent: Option<u64>, child: Option<u64>) -> Pid {
    match (parent, child) {
        (Some(parent), Some(child)) if parent <= child => Pid::try_from(ppid).unwrap_or(0),
        _ => 0,
    }
}

/// One TCP connection as Windows lists it: its two ends, the process that
/// opened it, and when it began, in 100 ns since 1601.
#[derive(Clone, Copy)]
struct Row {
    local: SocketAddr,
    remote: SocketAddr,
    pid: u32,
    created: u64,
}

/// An end of an IPv4 connection as a row holds it: the address as it lies
/// in memory, and the port in the low half of its field, both in network
/// byte order.
fn end_v4(address: u32, port: u32) -> SocketAddr {
    let ip = Ipv4Addr::from(address.to_ne_bytes());
    SocketAddr::new(ip.into(), u16::from_be(port as u16))
}

/// An end of an IPv6 connection. An IPv4 address mapped into IPv6, which
/// an IPv6 socket talking to an IPv4 one has, is that IPv4 address.
fn end_v6(address: [u8; 16], port: u32) -> SocketAddr {
    let ip = IpAddr::from(address).to_canonical();
    SocketAddr::new(ip, u16::from_be(port as u16))
}

/// The process that opened the connection from `peer` to `server`, and
/// when the connection began. Address and port both: another address can
/// use a port that a local client holds. A row names one process, so
/// there is no first started to choose, and a row no process holds any
/// more names none; rows that disagree on the process are not believed.
fn owner(rows: &[Row], peer: SocketAddr, server: SocketAddr) -> Option<(u32, u64)> {
    let is = |end: SocketAddr, want: SocketAddr| (end.ip(), end.port()) == (want.ip(), want.port());
    let mut held = rows
        .iter()
        .filter(|row| row.pid != 0 && is(row.local, peer) && is(row.remote, server));
    let first = held.next()?;
    held.try_fold((first.pid, first.created), |(pid, created), row| {
        (row.pid == pid).then_some((pid, created.min(row.created)))
    })
}

/// Whether a process that started at `started` was there when a
/// connection began at `created`. A row goes on naming the process that
/// opened it after that process is gone and its pid is another's: one
/// that started later did not open it.
fn predates(started: u64, created: u64) -> bool {
    started <= created
}

/// The SID a `TOKEN_USER` points to, when Windows wrote the structure at
/// the address `base`, where it now reads as `bytes`, and the SID lies
/// within them, as Windows puts it: `None` otherwise.
fn sid(bytes: &[u8], base: usize) -> Option<&[u8]> {
    let pointer = bytes.get(..size_of::<usize>())?.try_into().ok()?;
    let at = usize::from_ne_bytes(pointer).checked_sub(base)?;
    // A revision, the number of sub-authorities, six bytes of authority,
    // then four bytes to each sub-authority.
    let subs = usize::from(*bytes.get(at.checked_add(1)?)?);
    bytes.get(at..at + 8 + 4 * subs)
}

/// Whether the app known as `id` is the shell, whose image is `shell`.
/// Any process of that image is: Explorer can run its folder windows in
/// a process of their own, and a host is known by its image, so one such
/// window hosting an agent would make hosts of the desktop and the
/// taskbar too.
fn is_shell(id: &str, shell: Option<&str>) -> bool {
    shell == Some(id)
}

/// What stands for a bundle id on Windows: the path of an app's image,
/// in lower case, since Windows' file names ignore case, and without the
/// `\\?\` a long path can carry.
fn image_id(path: &str) -> String {
    let path = path.to_lowercase();
    match path.strip_prefix(r"\\?\") {
        Some(long) => match long.strip_prefix(r"unc\") {
            Some(share) => format!(r"\\{share}"),
            None => long.to_string(),
        },
        None => path,
    }
}

/// What of a top-level window says whether its process is an app.
#[derive(Clone, Copy)]
struct Window<'a> {
    visible: bool,
    /// Another window owns it, as a dialog's parent does.
    owned: bool,
    /// A tool window: a floating palette, kept off the taskbar.
    tool: bool,
    class: &'a str,
}

/// The class of the window a terminal's pseudoconsole keeps, out of
/// sight, for the programs inside to call their console's.
const PSEUDOCONSOLE: &str = "PseudoConsoleWindow";

/// Classes of window that make no app whatever else they say: a
/// pseudoconsole's is no app's, whichever process has it.
const NOT_APPS: [&str; 1] = [PSEUDOCONSOLE];

/// Whether `window` makes its process an app, as one with a button on the
/// taskbar is: it can be seen, nothing owns it, and it is no tool window.
fn is_app(window: Window) -> bool {
    window.visible && !window.owned && !window.tool && !NOT_APPS.contains(&window.class)
}

/// A top-level window, and the window that owns it, if one does, with the
/// process Windows gives that one to.
#[derive(Clone, Copy)]
struct Top<'a> {
    window: Window<'a>,
    owner: Option<(u32, Window<'a>)>,
}

/// The process whose app the process `pid` is seen in, from `windows`,
/// the top-level windows of `pid`: itself, if one of them makes it an app.
/// Else the terminal that shows its console, if that terminal says so.
/// Windows Terminal has its own window own the pseudoconsole window of
/// each console it shows, and nothing else ties to it a shell that
/// Windows started by itself and then handed to the terminal, as it does
/// one opened from the Start menu: that shell's parent is Explorer. A
/// pseudoconsole no window owns, as in Visual Studio Code's terminal,
/// says nothing, and the terminal is found above the shell, as its
/// parent. Nor does any other window that another process's owns: a
/// dialog put up over an app's window is no part of that app.
fn seen_in(pid: u32, windows: &[Top]) -> Option<u32> {
    if windows.iter().any(|top| is_app(top.window)) {
        return Some(pid);
    }
    windows.iter().find_map(|top| {
        let (terminal, window) = top.owner?;
        (top.window.class == PSEUDOCONSOLE && is_app(window)).then_some(terminal)
    })
}

/// Where a process keeps what it was started with. Its PEB points to its
/// parameters, and those hold the directory it works in and its command
/// line, each as a counted string: two 16-bit lengths, in bytes, then a
/// pointer to UTF-16. Windows documents next to none of it, so whatever
/// is read is checked for sense, and anything odd is nothing.
struct Layout {
    /// The size of a pointer.
    pointer: usize,
    /// In the PEB, where the pointer to the parameters is.
    params: usize,
    /// In the parameters, where the directory's string is.
    cwd: usize,
    /// And the command line's.
    command_line: usize,
}

/// The layout of a 64-bit process, whatever its processor.
const WIDE: Layout = Layout {
    pointer: 8,
    params: 0x20,
    cwd: 0x38,
    command_line: 0x70,
};

/// The layout of a 32-bit process's own PEB, which 64-bit Windows keeps
/// beside the 64-bit one it gives it: the directory such a process works
/// in is kept up to date only here.
const NARROW: Layout = Layout {
    pointer: 4,
    params: 0x10,
    cwd: 0x24,
    command_line: 0x40,
};

/// The integer of `width` bytes at `at` in `bytes`, which are a Windows
/// process's, so little-endian.
fn uint(bytes: &[u8], at: usize, width: usize) -> Option<u64> {
    let field = bytes.get(at..at.checked_add(width)?)?;
    let mut wide = [0; 8];
    wide.get_mut(..width)?.copy_from_slice(field);
    Some(u64::from_le_bytes(wide))
}

/// Where the counted string read as `bytes` keeps its text, in its own
/// process's memory, and how many bytes of it there are. `None` for one
/// that is empty, or that cannot be one.
fn counted(bytes: &[u8], layout: &Layout) -> Option<(u64, usize)> {
    let len = usize::try_from(uint(bytes, 0, 2)?).ok()?;
    let room = usize::try_from(uint(bytes, 2, 2)?).ok()?;
    let text = uint(bytes, layout.pointer, layout.pointer)?;
    (len > 0 && len % 2 == 0 && len <= room && text != 0).then_some((text, len))
}

/// As long as most paths get, and as all once did: `MAX_PATH`.
const USUAL: usize = 260;
/// As long as any gets: 32,767 characters and a NUL.
const LONGEST: usize = 1 << 15;

/// The path `write` writes into the buffer it is handed, saying how
/// many characters it wrote, or nothing if it wrote none. The buffer is
/// one of the `USUAL` length, on the stack, and one of the `LONGEST` only
/// where that got nothing, as for a path it is too short for.
fn path(mut write: impl FnMut(&mut [u16]) -> Option<usize>) -> Option<String> {
    let text = |buffer: &[u16], len| buffer.get(..len).map(String::from_utf16_lossy);
    let mut usual = [0u16; USUAL];
    if let Some(len) = write(&mut usual) {
        return text(&usual, len);
    }
    let mut long = vec![0u16; LONGEST];
    write(&mut long).and_then(|len| text(&long, len))
}

/// The text that `bytes` are in UTF-16, when they are all of that and
/// none of it a NUL: text that changed while it was being read can hold
/// its new end and, after it, what is left of the old.
fn utf16(bytes: &[u8]) -> Option<String> {
    let (units, []) = bytes.as_chunks::<2>() else {
        return None;
    };
    let units: Vec<u16> = units.iter().map(|&unit| u16::from_le_bytes(unit)).collect();
    if units.contains(&0) {
        return None;
    }
    String::from_utf16(&units).ok()
}

/// The directory a process's parameters say it works in. Windows keeps
/// it as a full path that ends with `\`, on a drive or a share, and the
/// path here is that without the `\`, unless it is a drive's root.
/// `None` for anything else, which was not read from where a directory
/// is kept: a wrong directory is worse than none.
fn directory(text: &str) -> Option<&str> {
    let dir = text.strip_suffix('\\')?;
    let drive =
        matches!(text.as_bytes(), [letter, b':', b'\\', ..] if letter.is_ascii_alphabetic());
    match dir.len() {
        2 if drive => Some(text),
        _ if drive => Some(dir),
        3.. if dir.starts_with(r"\\") => Some(dir),
        _ => None,
    }
}

/// The program a command line opens with, as Windows splits one: up to
/// the first blank outside quotes, without the quotes, which may open
/// and close anywhere in it.
fn argv0(line: &str) -> String {
    let mut quoted = false;
    line.chars()
        .take_while(|&c| {
            quoted ^= c == '"';
            quoted || !matches!(c, ' ' | '\t')
        })
        .filter(|&c| c != '"')
        .collect()
}

/// The name a process was started as, from its command line: the file
/// name of the program, as `name` shortens one. It is what was typed,
/// which the image's own name need not be.
fn started_as(line: &str) -> Option<String> {
    let program = argv0(line);
    let file = program.rsplit(['\\', '/']).next()?;
    Some(name(file)).filter(|name| !name.is_empty())
}

/// What Windows itself is asked.
#[cfg(windows)]
mod sys {
    use super::{
        Layout, NARROW, Row, Seen, Top, WIDE, Window, counted, end_v4, end_v6, path, predates, sid,
        uint, utf16,
    };
    use std::ffi::c_void;
    use windows_sys::Wdk::System::Threading::{
        NtQueryInformationProcess, ProcessBasicInformation, ProcessWow64Information,
    };
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_INSUFFICIENT_BUFFER, FILETIME, HANDLE, HWND, INVALID_HANDLE_VALUE,
        LPARAM, NO_ERROR,
    };
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCP6ROW_OWNER_MODULE, MIB_TCPROW_OWNER_MODULE,
        TCP_TABLE_OWNER_MODULE_CONNECTIONS,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
    use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TokenUser};
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetProcessTimes, OpenProcess, OpenProcessToken,
        PROCESS_BASIC_INFORMATION, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_VM_READ, QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetShellWindow, GetWindow,
        GetWindowLongW, GetWindowThreadProcessId, IsWindowVisible, WS_EX_TOOLWINDOW,
    };
    use windows_sys::core::BOOL;

    /// A handle say opened, closed when dropped.
    struct Handle(HANDLE);

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: the handle is open, and nothing else closes it.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// `pid` opened for `access`, if Windows allows this user that much.
    fn open(pid: u32, access: u32) -> Option<Handle> {
        // SAFETY: OpenProcess takes no pointers.
        let process = unsafe { OpenProcess(access, 0, pid) };
        (!process.is_null()).then_some(Handle(process))
    }

    /// When `process` started, in 100 ns since 1601.
    fn started(process: &Handle) -> Option<u64> {
        let mut times = [FILETIME::default(); 4];
        let [created, exited, kernel, user] = &mut times;
        // SAFETY: the handle is open, and each time has a FILETIME to go to.
        let ok = unsafe { GetProcessTimes(process.0, created, exited, kernel, user) };
        (ok != 0)
            .then(|| u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime))
    }

    /// Every process there is, each with its start if say may ask for it:
    /// its own user's, as a rule.
    pub(super) fn snapshot() -> Vec<Seen> {
        // SAFETY: CreateToolhelp32Snapshot takes no pointers.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Vec::new();
        }
        let snapshot = Handle(snapshot);
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut seen = Vec::new();
        // SAFETY: the snapshot is open, and `entry` says how large it is,
        // which is as much as Windows writes to it.
        let mut more = unsafe { Process32FirstW(snapshot.0, &mut entry) };
        while more != 0 {
            let exe = &entry.szExeFile;
            let exe = &exe[..exe.iter().position(|&c| c == 0).unwrap_or(exe.len())];
            seen.push(Seen {
                pid: entry.th32ProcessID,
                ppid: entry.th32ParentProcessID,
                exe: String::from_utf16_lossy(exe),
                started: open(entry.th32ProcessID, PROCESS_QUERY_LIMITED_INFORMATION)
                    .and_then(|process| started(&process)),
            });
            // SAFETY: as for the first.
            more = unsafe { Process32NextW(snapshot.0, &mut entry) };
        }
        seen
    }

    /// Every row of Windows' table of the TCP connections of one address
    /// `family`, each with the process that opened it and when. `T` is
    /// that family's row: nothing but integers.
    fn tcp_table<T: Copy>(family: u16) -> Vec<T> {
        // The buffer is whole `u64`s, which is as strictly as a row is
        // aligned; the rows follow a 32-bit count, aligned as they are.
        const { assert!(align_of::<T>() <= align_of::<u64>()) };
        let first = size_of::<u32>().next_multiple_of(align_of::<T>());
        let mut buf: Vec<u64> = Vec::new();
        // The table can grow between being sized and being read.
        for _ in 0..4 {
            let len = size_of_val(buf.as_slice());
            let Ok(mut size) = u32::try_from(len) else {
                break;
            };
            // SAFETY: Windows writes at most `size` bytes, the buffer's
            // length, and when those are too few only `size`, to what it
            // needs.
            let status = unsafe {
                GetExtendedTcpTable(
                    buf.as_mut_ptr().cast(),
                    &mut size,
                    0,
                    u32::from(family),
                    TCP_TABLE_OWNER_MODULE_CONNECTIONS,
                    0,
                )
            };
            if status == ERROR_INSUFFICIENT_BUFFER {
                // Room for a few more than it has now: a busy machine
                // opens connections between the sizing and the reading.
                let room = size as usize + 16 * size_of::<T>();
                buf = vec![0; room.div_ceil(size_of::<u64>())];
                continue;
            }
            let Some(head) = buf.first().filter(|_| status == NO_ERROR) else {
                break;
            };
            let [a, b, c, d, ..] = head.to_ne_bytes();
            let count = u32::from_ne_bytes([a, b, c, d]) as usize;
            if len < first || count > (len - first) / size_of::<T>() {
                break;
            }
            // SAFETY: `count` rows from `first` on lie within the buffer,
            // as just checked, which is aligned for them, and any bytes
            // make a row.
            let rows = unsafe {
                let rows = buf.as_ptr().cast::<u8>().add(first).cast::<T>();
                std::slice::from_raw_parts(rows, count)
            };
            return rows.to_vec();
        }
        Vec::new()
    }

    /// Every TCP connection of this machine, IPv4 then IPv6.
    pub(super) fn connections() -> Vec<Row> {
        let v4 = tcp_table::<MIB_TCPROW_OWNER_MODULE>(AF_INET);
        let v4 = v4.iter().map(|row| Row {
            local: end_v4(row.dwLocalAddr, row.dwLocalPort),
            remote: end_v4(row.dwRemoteAddr, row.dwRemotePort),
            pid: row.dwOwningPid,
            created: u64::try_from(row.liCreateTimestamp).unwrap_or(0),
        });
        let v6 = tcp_table::<MIB_TCP6ROW_OWNER_MODULE>(AF_INET6);
        let v6 = v6.iter().map(|row| Row {
            local: end_v6(row.ucLocalAddr, row.dwLocalPort),
            remote: end_v6(row.ucRemoteAddr, row.dwRemotePort),
            pid: row.dwOwningPid,
            created: u64::try_from(row.liCreateTimestamp).unwrap_or(0),
        });
        v4.chain(v6).collect()
    }

    /// The SID of the user `process` runs as, byte for byte.
    fn user(process: HANDLE) -> Option<Vec<u8>> {
        let mut token = std::ptr::null_mut();
        // SAFETY: the process handle is open, and the token's has a place
        // to go to.
        if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
            return None;
        }
        let token = Handle(token);
        // A TOKEN_USER and the SID it points to, 68 bytes at most, in
        // `u64`s since Windows wants the buffer aligned.
        let mut buf = [0u64; 16];
        let mut len = 0;
        // SAFETY: Windows writes at most the buffer's size, which it is
        // told, and how much it wrote to `len`.
        let ok = unsafe {
            GetTokenInformation(
                token.0,
                TokenUser,
                buf.as_mut_ptr().cast(),
                size_of_val(&buf) as u32,
                &mut len,
            )
        };
        if ok == 0 {
            return None;
        }
        let bytes: Vec<u8> = buf.iter().flat_map(|word| word.to_ne_bytes()).collect();
        let written = bytes.get(..len as usize)?;
        sid(written, buf.as_ptr() as usize).map(<[u8]>::to_vec)
    }

    /// Whether `process` runs as the user say does.
    fn mine(process: &Handle) -> bool {
        // SAFETY: takes nothing, and gives a pseudo-handle, never closed.
        let me = unsafe { GetCurrentProcess() };
        user(process.0).is_some_and(|theirs| user(me) == Some(theirs))
    }

    /// Whether `pid` runs as this user, and was running at `created`.
    pub(super) fn mine_since(pid: u32, created: u64) -> bool {
        let Some(process) = open(pid, PROCESS_QUERY_LIMITED_INFORMATION) else {
            return false;
        };
        let (mine, started) = (mine(&process), started(&process));
        tracing::trace!(
            "pid {pid}: this user's {mine}, started {started:?}, its connection began {created}"
        );
        mine && started.is_some_and(|started| predates(started, created))
    }

    /// The path of the image `pid` runs, as Windows gives it.
    pub(super) fn image(pid: u32) -> Option<String> {
        let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
        path(|buffer| {
            let mut len = buffer.len() as u32;
            // SAFETY: `len` goes in as the buffer's length, which is as
            // much as Windows writes, and comes out as the path's.
            let ok = unsafe {
                QueryFullProcessImageNameW(
                    process.0,
                    PROCESS_NAME_WIN32,
                    buffer.as_mut_ptr(),
                    &mut len,
                )
            };
            (ok != 0).then_some(len as usize)
        })
    }

    /// The process Windows gives `window` to.
    fn process_of(window: HWND) -> Option<u32> {
        let mut pid = 0;
        // SAFETY: the pid has a place to go to; a window that is none, or
        // gone, is answered with no thread.
        let thread = unsafe { GetWindowThreadProcessId(window, &mut pid) };
        (thread != 0 && pid != 0).then_some(pid)
    }

    /// The process of the shell's desktop window: Explorer, as a rule.
    pub(super) fn shell() -> Option<u32> {
        // SAFETY: GetShellWindow takes nothing.
        process_of(unsafe { GetShellWindow() })
    }

    /// What a window says of itself, as a `Window` has it, with its class
    /// to keep.
    struct Said {
        visible: bool,
        owned: bool,
        tool: bool,
        class: String,
    }

    impl Said {
        fn window(&self) -> Window<'_> {
            Window {
                visible: self.visible,
                owned: self.owned,
                tool: self.tool,
                class: &self.class,
            }
        }
    }

    /// What `window` says of itself, and the window that owns it, which
    /// is none if none does.
    fn said(window: HWND) -> (Said, HWND) {
        let mut class = [0u16; 256];
        // SAFETY: each call is given a window Windows handed over, and
        // the class is written within the buffer's length. A window gone
        // since is answered with zeros.
        let (visible, owner, style, len) = unsafe {
            (
                IsWindowVisible(window) != 0,
                GetWindow(window, GW_OWNER),
                GetWindowLongW(window, GWL_EXSTYLE) as u32,
                GetClassNameW(window, class.as_mut_ptr(), class.len() as i32),
            )
        };
        let class = class.get(..usize::try_from(len).unwrap_or(0));
        let said = Said {
            visible,
            owned: !owner.is_null(),
            tool: style & WS_EX_TOOLWINDOW != 0,
            class: String::from_utf16_lossy(class.unwrap_or(&[])),
        };
        (said, owner)
    }

    /// The process `seen_in` asks about, and each of its top-level
    /// windows found so far, with the process and the window that owns it.
    struct Search {
        pid: u32,
        found: Vec<(Said, Option<(u32, Said)>)>,
    }

    /// The process whose app `pid` is seen in, as `super::seen_in` tells
    /// from `pid`'s top-level windows.
    pub(super) fn seen_in(pid: u32) -> Option<u32> {
        let found = Vec::new();
        let mut search = Search { pid, found };
        // SAFETY: `visit` is handed `search`, which outlives the call and
        // is touched by nothing else during it.
        unsafe { EnumWindows(Some(visit), &raw mut search as LPARAM) };
        let windows: Vec<Top> = search.found.iter().map(top).collect();
        super::seen_in(pid, &windows)
    }

    /// A window found and its owner, as `super::seen_in` weighs them.
    fn top((window, owner): &(Said, Option<(u32, Said)>)) -> Top<'_> {
        Top {
            window: window.window(),
            owner: owner.as_ref().map(|(pid, owner)| (*pid, owner.window())),
        }
    }

    /// What `EnumWindows` calls with each top-level window: those of the
    /// process sought are kept.
    unsafe extern "system" fn visit(window: HWND, search: LPARAM) -> BOOL {
        // SAFETY: `search` is the `Search` that `seen_in` lends for as
        // long as `EnumWindows` runs, its only caller.
        let search = unsafe { &mut *(search as *mut Search) };
        if process_of(window) != Some(search.pid) {
            return 1;
        }
        let (window, owner) = said(window);
        // No process is given a window that is none.
        let owner = process_of(owner).map(|pid| (pid, said(owner).0));
        let Said {
            visible,
            owned,
            tool,
            class,
        } = &window;
        let owners = owner.as_ref().map(|(pid, owner)| {
            let Said {
                visible,
                owned,
                tool,
                class,
            } = owner;
            format!(
                ", by pid {pid}'s of class {class:?}, visible {visible}, owned {owned}, tool {tool}"
            )
        });
        tracing::trace!(
            "pid {}: a window of class {class:?}, visible {visible}, owned {owned}, tool {tool}{}",
            search.pid,
            owners.unwrap_or_default()
        );
        search.found.push((window, owner));
        1
    }

    /// `len` bytes of `process`'s memory from `address` on: all or none.
    fn read(process: &Handle, address: u64, len: usize) -> Option<Vec<u8>> {
        let address = usize::try_from(address).ok()?;
        let mut buf = vec![0u8; len];
        let mut got = 0;
        // SAFETY: Windows writes at most `len` bytes, the buffer's length.
        // The address is one in the other process, which Windows checks
        // and this one never follows.
        let ok = unsafe {
            ReadProcessMemory(
                process.0,
                address as *const c_void,
                buf.as_mut_ptr().cast(),
                len,
                &mut got,
            )
        };
        (ok != 0 && got == len).then_some(buf)
    }

    /// Where `process` keeps the PEB to read, and how that is laid out:
    /// its 32-bit one if it has one, as a 32-bit process on 64-bit Windows
    /// does, and else its only one.
    fn peb(process: &Handle) -> Option<(u64, &'static Layout)> {
        let (mut narrow, mut len) = (0usize, 0);
        // SAFETY: the answer is one integer the size of a pointer, which
        // `narrow` is, and Windows writes no more than the size it is told.
        let status = unsafe {
            NtQueryInformationProcess(
                process.0,
                ProcessWow64Information,
                (&raw mut narrow).cast(),
                size_of::<usize>() as u32,
                &mut len,
            )
        };
        if status < 0 || len as usize != size_of::<usize>() {
            return None;
        }
        if narrow != 0 {
            return Some((narrow as u64, &NARROW));
        }
        let mut basic = PROCESS_BASIC_INFORMATION::default();
        // SAFETY: Windows writes no more than the structure's size, which
        // it is told.
        let status = unsafe {
            NtQueryInformationProcess(
                process.0,
                ProcessBasicInformation,
                (&raw mut basic).cast(),
                size_of::<PROCESS_BASIC_INFORMATION>() as u32,
                &mut len,
            )
        };
        let whole = status >= 0 && len as usize == size_of::<PROCESS_BASIC_INFORMATION>();
        (whole && !basic.PebBaseAddress.is_null()).then_some((basic.PebBaseAddress as u64, &WIDE))
    }

    /// A string `pid` was started with, which `field` finds in the layout
    /// of its parameters. This user's processes only, and `None` unless
    /// each read comes back whole and makes sense.
    pub(super) fn parameter(pid: u32, field: fn(&Layout) -> usize) -> Option<String> {
        // A 32-bit say could not read a 64-bit process this way.
        if cfg!(not(target_pointer_width = "64")) {
            return None;
        }
        let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ;
        let process = open(pid, access).filter(mine)?;
        let (peb, layout) = peb(&process)?;
        let params = read(
            &process,
            peb.checked_add(layout.params as u64)?,
            layout.pointer,
        )?;
        let params = uint(&params, 0, layout.pointer)?;
        let string = params.checked_add(field(layout) as u64)?;
        let (text, len) = counted(&read(&process, string, 2 * layout.pointer)?, layout)?;
        utf16(&read(&process, text, len)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(pid: u32, ppid: u32, exe: &str, started: Option<u64>) -> Seen {
        Seen {
            pid,
            ppid,
            exe: exe.into(),
            started,
        }
    }

    #[test]
    fn a_process_is_named_by_its_image_in_lower_case_without_exe() {
        assert_eq!(name("WindowsTerminal.exe"), "windowsterminal");
        assert_eq!(name("claude.exe"), "claude");
        assert_eq!(name("PING.EXE"), "ping");
        assert_eq!(name("System"), "system");
        assert_eq!(name("more.com"), "more.com", "only `.exe` goes");
        assert_eq!(name("exe"), "exe");
    }

    #[test]
    fn a_parent_that_started_after_its_child_is_no_parent() {
        assert_eq!(parent(900, Some(1_000), Some(2_000)), 900);
        assert_eq!(
            parent(900, Some(2_000), Some(2_000)),
            900,
            "in the same tick of the clock"
        );
        assert_eq!(parent(900, Some(2_001), Some(2_000)), 0, "a reused pid");
        assert_eq!(parent(900, None, Some(2_000)), 0, "gone, or out of reach");
        assert_eq!(parent(900, Some(1_000), None), 0);
        assert_eq!(parent(u32::MAX, Some(1_000), Some(2_000)), 0, "no pid");
    }

    /// Explorer (900) outlived the userinit that started it, whose pid
    /// (800) a later process has; Windows Terminal (1000) runs `pwsh`
    /// (1100), which runs Claude Code (1200).
    #[test]
    fn a_snapshot_becomes_the_table_with_only_the_parents_to_believe() {
        let procs = table(&[
            seen(0, 0, "[System Process]", None),
            seen(4, 0, "System", None),
            seen(700, 4, "services.exe", None),
            seen(710, 700, "svchost.exe", Some(40_000)),
            seen(800, 710, "RuntimeBroker.exe", Some(50_000)),
            seen(900, 800, "explorer.exe", Some(10_000)),
            seen(1000, 900, "WindowsTerminal.exe", Some(20_000)),
            seen(1100, 1000, "pwsh.exe", Some(20_000)),
            seen(1200, 1100, "claude.exe", Some(30_005)),
        ]);
        let parents = |pid: Pid| procs[&pid].ppid;
        assert!(!procs.contains_key(&0), "the idle process is none");
        assert_eq!(procs.len(), 8);
        assert_eq!(
            (parents(1200), parents(1100), parents(1000)),
            (1100, 1000, 900)
        );
        assert_eq!(parents(900), 0, "its parent's pid is a stranger's now");
        assert_eq!(parents(710), 0, "its parent's start is out of reach");
        assert_eq!(parents(4), 0);
        assert_eq!(procs[&1000].name, "windowsterminal");
        assert_eq!(procs[&1200].started, Some(3_000), "in microseconds");
        assert_eq!(procs[&4].started, None);
    }

    fn at(address: &str) -> SocketAddr {
        address.parse().unwrap()
    }

    fn row(local: &str, remote: &str, pid: u32, created: u64) -> Row {
        Row {
            local: at(local),
            remote: at(remote),
            pid,
            created,
        }
    }

    #[test]
    fn a_rows_end_is_an_address_and_a_port_in_network_byte_order() {
        // 127.0.0.1 lies in memory as 7F 00 00 01, port 8000 as 1F 40.
        let port = u32::from(8000u16.to_be());
        let loopback = u32::from_ne_bytes([127, 0, 0, 1]);
        assert_eq!(end_v4(loopback, port), at("127.0.0.1:8000"));
        assert_eq!(
            end_v4(u32::from_ne_bytes([127, 0, 0, 2]), port | 0xABCD_0000),
            at("127.0.0.2:8000"),
            "the high half of a port is noise"
        );
        let mut v6 = [0; 16];
        v6[15] = 1;
        assert_eq!(end_v6(v6, port), at("[::1]:8000"));
        let mapped = Ipv4Addr::LOCALHOST.to_ipv6_mapped().octets();
        assert_eq!(
            end_v6(mapped, port),
            at("127.0.0.1:8000"),
            "IPv4 mapped into IPv6"
        );
    }

    #[test]
    fn a_connection_is_found_by_its_local_then_remote_end() {
        let rows = [
            row("127.0.0.1:8000", "127.0.0.1:50000", 10, 100),
            row("127.0.0.1:50000", "127.0.0.1:8000", 20, 110),
            row("127.0.0.1:50001", "127.0.0.1:8000", 30, 120),
            row("[::1]:50000", "[::1]:8000", 40, 130),
        ];
        let (client, server) = (at("127.0.0.1:50000"), at("127.0.0.1:8000"));
        assert_eq!(owner(&rows, client, server), Some((20, 110)), "the client");
        assert_eq!(owner(&rows, server, client), Some((10, 100)), "the server");
        assert_eq!(owner(&rows, at("127.0.0.1:50002"), server), None);
        let v6 = (at("[::1]:50000"), at("[::1]:8000"));
        assert_eq!(owner(&rows, v6.0, v6.1), Some((40, 130)));
        assert_eq!(owner(&rows, v6.0, server), None, "IPv6, not IPv4");
    }

    /// Another account can connect from another of this machine's
    /// addresses, on a port that a client of this user holds on 127.0.0.1.
    #[test]
    fn the_same_ports_at_another_address_are_another_connection() {
        let rows = [
            row("127.0.0.1:50000", "127.0.0.1:8000", 20, 100),
            row("127.0.0.2:50000", "127.0.0.1:8000", 30, 100),
        ];
        let server = at("127.0.0.1:8000");
        let found = |peer, server| owner(&rows, at(peer), server).map(|(pid, _)| pid);
        assert_eq!(found("127.0.0.1:50000", server), Some(20));
        assert_eq!(found("127.0.0.2:50000", server), Some(30));
        assert_eq!(found("127.0.0.3:50000", server), None);
        assert_eq!(found("127.0.0.1:50000", at("127.0.0.2:8000")), None);
    }

    /// A client on an IPv6 socket, as Java's are, reaches an IPv4 server
    /// through the mapped address; the server sees an IPv4 peer.
    #[test]
    fn a_dual_stack_socket_is_found_by_its_ipv4_ends() {
        let mapped = Ipv4Addr::LOCALHOST.to_ipv6_mapped().octets();
        let port = |port: u16| u32::from(port.to_be());
        let rows = [Row {
            local: end_v6(mapped, port(50_000)),
            remote: end_v6(mapped, port(8000)),
            pid: 20,
            created: 100,
        }];
        let (client, server) = (at("127.0.0.1:50000"), at("127.0.0.1:8000"));
        assert_eq!(owner(&rows, client, server), Some((20, 100)));
    }

    #[test]
    fn rows_that_disagree_on_the_process_are_not_believed() {
        let (client, server) = ("127.0.0.1:50000", "127.0.0.1:8000");
        let held = |pid, created| row(client, server, pid, created);
        let owner = |rows: &[Row]| owner(rows, at(client), at(server));
        assert_eq!(owner(&[held(0, 50)]), None, "closing: no process holds it");
        assert_eq!(owner(&[held(0, 50), held(20, 100)]), Some((20, 100)));
        assert_eq!(
            owner(&[held(20, 100), held(20, 90)]),
            Some((20, 90)),
            "listed twice: it began no later than either says"
        );
        assert_eq!(owner(&[held(20, 100), held(30, 100)]), None);
    }

    #[test]
    fn a_process_that_started_after_a_connection_began_did_not_open_it() {
        assert!(predates(100, 200));
        assert!(predates(200, 200), "in the same tick of the clock");
        assert!(!predates(201, 200), "a reused pid");
        assert!(!predates(1, 0), "a row that says no time");
    }

    #[test]
    fn a_users_sid_is_read_only_from_within_what_windows_wrote() {
        // S-1-5-21-1-2-3-1001: revision 1, five sub-authorities, authority 5.
        let mut user = vec![1, 5, 0, 0, 0, 0, 0, 5];
        for sub in [21u32, 1, 2, 3, 1001] {
            user.extend(sub.to_le_bytes());
        }
        // A TOKEN_USER: a pointer to the SID and its attributes, then, as
        // Windows writes it, the SID itself.
        let base = 0x1000usize;
        let mut bytes = (base + 16).to_ne_bytes().to_vec();
        bytes.resize(16, 0);
        bytes.extend(&user);
        assert_eq!(sid(&bytes, base), Some(user.as_slice()));
        assert_eq!(sid(&bytes[..bytes.len() - 1], base), None, "cut short");
        assert_eq!(sid(&bytes, base + 32), None, "it points before them");
        assert_eq!(sid(&bytes, base - 64), None, "and here past them");
        assert_eq!(sid(&[], base), None);
    }

    #[test]
    fn an_app_is_known_by_its_images_path_in_lower_case() {
        assert_eq!(
            image_id(r"C:\Program Files\WindowsApps\Terminal_1.21\WindowsTerminal.exe"),
            r"c:\program files\windowsapps\terminal_1.21\windowsterminal.exe"
        );
        assert_eq!(
            image_id(r"\\?\C:\Users\Me\AppData\Local\Programs\Microsoft VS Code\Code.exe"),
            r"c:\users\me\appdata\local\programs\microsoft vs code\code.exe"
        );
        assert_eq!(
            image_id(r"\\?\UNC\Server\Share\WezTerm\wezterm-gui.exe"),
            r"\\server\share\wezterm\wezterm-gui.exe"
        );
        assert_eq!(
            image_id(r"\\Server\Share\App.exe"),
            r"\\server\share\app.exe"
        );
    }

    #[test]
    fn a_window_that_shows_and_stands_alone_makes_its_process_an_app() {
        let window = |class| Window {
            visible: true,
            owned: false,
            tool: false,
            class,
        };
        for class in [
            "CASCADIA_HOSTING_WINDOW_CLASS",
            "Chrome_WidgetWin_1",
            "ConsoleWindowClass",
            "mintty",
            "",
        ] {
            assert!(is_app(window(class)), "{class}");
        }
        let hidden = Window {
            visible: false,
            ..window("Chrome_WidgetWin_1")
        };
        assert!(!is_app(hidden), "a helper's, or an app's gone to the tray");
        let dialog = Window {
            owned: true,
            ..window("#32770")
        };
        assert!(!is_app(dialog), "another window's dialog");
        let palette = Window {
            tool: true,
            ..window("Chrome_WidgetWin_1")
        };
        assert!(!is_app(palette), "a tool window");
        assert!(
            !is_app(window("PseudoConsoleWindow")),
            "the console of a shell inside a terminal, were it to show"
        );
    }

    // Windows as a Windows 11 showed them: Windows Terminal 1.24, Visual
    // Studio Code 1.141, a classic console.

    /// Windows Terminal's own window, the one with a button on the taskbar.
    const TERMINAL: Window = Window {
        visible: true,
        owned: false,
        tool: false,
        class: "CASCADIA_HOSTING_WINDOW_CLASS",
    };

    /// The pseudoconsole window of a shell whose console Windows Terminal
    /// shows: it counts as visible, and the terminal's window owns it.
    const SHOWN: Window = Window {
        visible: true,
        owned: true,
        tool: true,
        class: "PseudoConsoleWindow",
    };

    /// That of a shell in Visual Studio Code's terminal, or under a
    /// console that is no window: hidden, and no window's.
    const UNSHOWN: Window = Window {
        visible: false,
        owned: false,
        tool: true,
        class: "PseudoConsoleWindow",
    };

    /// A window `owner`'s process `pid` owns.
    fn owned_by(window: Window<'static>, pid: u32, owner: Window<'static>) -> Top<'static> {
        Top {
            window,
            owner: Some((pid, owner)),
        }
    }

    fn alone(window: Window<'static>) -> Top<'static> {
        Top {
            window,
            owner: None,
        }
    }

    /// PowerShell from the Start menu, or cmd from Win+R: Windows starts
    /// the shell, whose parent is Explorer, and hands its console to
    /// Windows Terminal, which is no ancestor of it. Opened by the
    /// terminal itself, the shell has the same window, owned the same.
    #[test]
    fn a_shell_is_seen_in_the_terminal_whose_window_owns_its_pseudoconsole() {
        let (shell, terminal) = (6212, 3684);
        let console = owned_by(SHOWN, terminal, TERMINAL);
        assert_eq!(seen_in(shell, &[console]), Some(terminal));
    }

    #[test]
    fn a_process_with_a_window_that_makes_it_an_app_is_seen_in_itself() {
        let classic = Window {
            class: "ConsoleWindowClass",
            ..TERMINAL
        };
        assert_eq!(seen_in(3684, &[alone(TERMINAL)]), Some(3684));
        assert_eq!(seen_in(5624, &[alone(classic)]), Some(5624), "a console");
        // A shell in the terminal that puts up a window of its own.
        let form = Window {
            class: "WindowsForms10.Window.8.app.0.50a35c_r8_ad1",
            ..TERMINAL
        };
        let both = [owned_by(SHOWN, 3684, TERMINAL), alone(form)];
        assert_eq!(seen_in(9484, &both), Some(9484), "its own comes first");
    }

    /// Visual Studio Code's terminal, and a console that is no window, as
    /// `callbox start` runs say under: the terminal is found as the shell's
    /// parent there, or there is none.
    #[test]
    fn a_pseudoconsole_no_window_owns_says_nothing_of_where_its_shell_is_seen() {
        assert_eq!(seen_in(1532, &[alone(UNSHOWN)]), None);
        assert_eq!(seen_in(1532, &[alone(SHOWN)]), None, "were it to show");
        assert_eq!(seen_in(1532, &[]), None, "no window at all");
    }

    #[test]
    fn a_shell_is_not_seen_in_a_window_that_makes_no_app() {
        let hidden = Window {
            visible: false,
            ..TERMINAL
        };
        let console = owned_by(SHOWN, 3684, hidden);
        assert_eq!(seen_in(6212, &[console]), None, "a terminal in the tray");
        let palette = Window {
            tool: true,
            ..TERMINAL
        };
        let console = owned_by(SHOWN, 3684, palette);
        assert_eq!(seen_in(6212, &[console]), None, "a tool window's");
        let dialog = Window {
            owned: true,
            ..TERMINAL
        };
        let console = owned_by(SHOWN, 3684, dialog);
        assert_eq!(seen_in(6212, &[console]), None, "a window owned in turn");
        let console = owned_by(SHOWN, 2204, UNSHOWN);
        assert_eq!(seen_in(6212, &[console]), None, "another pseudoconsole's");
    }

    /// Only a pseudoconsole ties a process to another's window: a dialog
    /// one app puts up over another's window makes it no part of that app.
    #[test]
    fn a_window_another_process_owns_is_not_where_its_process_is_seen() {
        let dialog = Window {
            class: "#32770",
            ..SHOWN
        };
        assert_eq!(seen_in(700, &[owned_by(dialog, 3684, TERMINAL)]), None);
        let shown = Window {
            tool: false,
            ..dialog
        };
        assert_eq!(seen_in(700, &[owned_by(shown, 3684, TERMINAL)]), None);
    }

    /// What Windows' own structures come to, by the size of a pointer.
    #[test]
    fn each_layout_is_that_of_windows_structures_for_its_pointers() {
        for (layout, pointer) in [(&WIDE, 8), (&NARROW, 4)] {
            assert_eq!(layout.pointer, pointer);
            // A PEB opens with four bytes of flags, padded to a pointer,
            // then a mutant, the image's base and the loader's data.
            assert_eq!(layout.params, 4 * pointer);
            // The parameters open with four 32-bit lengths and flags, a
            // console's handle, its flags, padded, and three more handles.
            assert_eq!(layout.cwd, 16 + 5 * pointer);
            // The directory's string and its handle, then two more
            // strings: where DLLs are sought, and the image's path.
            assert_eq!(layout.command_line, layout.cwd + 7 * pointer);
        }
        assert_eq!(
            (WIDE.params, WIDE.cwd, WIDE.command_line),
            (0x20, 0x38, 0x70)
        );
        let narrow = (NARROW.params, NARROW.cwd, NARROW.command_line);
        assert_eq!(narrow, (0x10, 0x24, 0x40));
    }

    /// A counted string as a process of `layout` keeps one.
    fn string(layout: &Layout, len: u16, room: u16, text: u64) -> Vec<u8> {
        let mut bytes = vec![0; 2 * layout.pointer];
        bytes[..2].copy_from_slice(&len.to_le_bytes());
        bytes[2..4].copy_from_slice(&room.to_le_bytes());
        bytes[layout.pointer..].copy_from_slice(&text.to_le_bytes()[..layout.pointer]);
        bytes
    }

    #[test]
    fn a_counted_string_says_where_its_text_is_and_how_long() {
        for layout in [&WIDE, &NARROW] {
            let read = |len, room, text| counted(&string(layout, len, room, text), layout);
            assert_eq!(read(34, 520, 0x2_0000), Some((0x2_0000, 34)));
            assert_eq!(read(34, 34, 0x2_0000), Some((0x2_0000, 34)));
            assert_eq!(read(0, 520, 0x2_0000), None, "empty");
            assert_eq!(read(33, 520, 0x2_0000), None, "half a character");
            assert_eq!(read(34, 32, 0x2_0000), None, "longer than its room");
            assert_eq!(read(34, 520, 0), None, "no text");
            let cut = &string(layout, 34, 520, 0x2_0000)[..layout.pointer];
            assert_eq!(counted(cut, layout), None, "cut short");
        }
        let high = 0x7FF6_1234_0000;
        assert_eq!(counted(&string(&WIDE, 2, 2, high), &WIDE), Some((high, 2)));
    }

    #[test]
    fn an_integer_is_read_little_endian_from_within_the_bytes() {
        let bytes = [0x78, 0x56, 0x34, 0x12, 0xEF, 0xCD, 0xAB, 0x90];
        assert_eq!(uint(&bytes, 0, 2), Some(0x5678));
        assert_eq!(uint(&bytes, 0, 4), Some(0x1234_5678));
        assert_eq!(uint(&bytes, 0, 8), Some(0x90AB_CDEF_1234_5678));
        assert_eq!(uint(&bytes, 4, 4), Some(0x90AB_CDEF));
        assert_eq!(uint(&bytes, 6, 4), None, "past the end");
        assert_eq!(uint(&bytes, usize::MAX, 2), None);
    }

    #[test]
    fn text_is_read_from_well_formed_utf_16_only() {
        let text = "C:\\Üsers\\😀\\";
        let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(utf16(&bytes).as_deref(), Some(text));
        assert_eq!(utf16(&[0x00, 0xD8]), None, "half a surrogate pair");
        assert_eq!(utf16(&bytes[..3]), None, "half a character");
        // A directory changed while it was being read: the new one, its
        // end, and what is left of the old.
        let torn: Vec<u8> = "C:\\tmp\\\0\\code\\psst\\"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(utf16(&torn), None, "no text holds a NUL");
    }

    #[test]
    fn the_shell_is_every_process_of_its_image() {
        let explorer = r"c:\windows\explorer.exe";
        assert!(is_shell(explorer, Some(explorer)), "a folder window's too");
        assert!(!is_shell(
            r"c:\program files\wt\windowsterminal.exe",
            Some(explorer)
        ));
        assert!(
            !is_shell(explorer, None),
            "no shell, as when it is replaced"
        );
    }

    #[test]
    fn a_directory_is_a_full_path_that_ends_with_a_separator() {
        let home = r"C:\Users\me\code\psst";
        assert_eq!(directory(r"C:\Users\me\code\psst\"), Some(home));
        assert_eq!(directory(r"C:\"), Some(r"C:\"), "a drive's root keeps it");
        let share = r"\\server\share\work";
        assert_eq!(directory(r"\\server\share\work\"), Some(share));
        for wrong in [
            r"C:\Users\me",
            r"C:\Windows\system32\cmd.exe",
            r"Users\me\",
            r"\Users\me\",
            r"C:Users\",
            r"1:\Users\",
            r"\\",
            r"\\\",
            r"\",
            "",
        ] {
            assert_eq!(directory(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn a_process_was_started_as_the_program_its_command_line_opens_with() {
        let node = r#""C:\Program Files\nodejs\node.exe" "C:\a b\cli.js" --flag"#;
        assert_eq!(argv0(node), r"C:\Program Files\nodejs\node.exe");
        assert_eq!(argv0("claude --continue"), "claude");
        assert_eq!(argv0("ping\t-n 30"), "ping");
        assert_eq!(argv0(r#""C:\never closed\x.exe"#), r"C:\never closed\x.exe");
        // A quote may open anywhere in the program's name, and close.
        let inside = r#"C:\"Program Files"\nodejs\node.exe cli.js"#;
        assert_eq!(argv0(inside), r"C:\Program Files\nodejs\node.exe");
        assert_eq!(started_as(inside).as_deref(), Some("node"));
        assert_eq!(argv0(r#""a b"c d"#), "a bc");

        assert_eq!(started_as(node).as_deref(), Some("node"));
        assert_eq!(started_as("claude").as_deref(), Some("claude"));
        let typed = r"C:\Users\me\.local\bin\Claude.EXE --continue";
        assert_eq!(started_as(typed).as_deref(), Some("claude"));
        let bash = "C:/msys64/usr/bin/bash.exe -l";
        assert_eq!(started_as(bash).as_deref(), Some("bash"));
        for nameless in ["", r#""" --flag"#, r"C:\dir\ --flag"] {
            assert_eq!(started_as(nameless), None, "{nameless:?}");
        }
    }

    /// Windows writing `text` into the buffers it is handed, each of
    /// whose lengths `handed` notes: all of it, or nothing if it does
    /// not fit.
    fn writing(text: &str, handed: &mut Vec<usize>) -> impl FnMut(&mut [u16]) -> Option<usize> {
        let text: Vec<u16> = text.encode_utf16().collect();
        move |buffer| {
            handed.push(buffer.len());
            buffer.get_mut(..text.len())?.copy_from_slice(&text);
            Some(text.len())
        }
    }

    /// The keyboard hook asks at each press of the trigger.
    #[test]
    fn a_path_is_read_into_a_short_buffer_and_a_long_one_only_if_it_does_not_fit() {
        let exe = r"C:\Program Files\WindowsApps\Terminal\WindowsTerminal.exe";
        let mut handed = vec![];
        assert_eq!(path(writing(exe, &mut handed)).as_deref(), Some(exe));
        assert_eq!(handed, [260], "no more asked of the hook than that");

        let deep = format!(r"\\?\C:\{}\app.exe", "deep".repeat(100));
        let mut handed = vec![];
        assert_eq!(path(writing(&deep, &mut handed)), Some(deep.clone()));
        assert_eq!(handed, [260, 1 << 15]);
    }

    #[test]
    fn a_path_windows_will_not_give_is_none() {
        let mut asked = 0;
        let refused = path(|_| {
            asked += 1;
            None
        });
        assert_eq!((refused, asked), (None, 2), "with each buffer, no more");
        assert_eq!(path(|buffer| Some(buffer.len() + 1)), None, "too long");
    }
}
