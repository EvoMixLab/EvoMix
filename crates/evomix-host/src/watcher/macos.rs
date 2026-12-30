//! What macOS says about running programs.
//!
//! It notes for each program which one is responsible for it. A program inherits that from the one
//! that starts it, whatever happens to its parent, its session or its variables.
#![expect(unsafe_code, reason = "macOS offers all of this only to C")]

use std::ffi::{CString, OsStr, c_int};
use std::mem::MaybeUninit;
use std::os::unix::ffi::OsStrExt;
use std::{env, io, ptr};

use libc::{
    _NSGetEnviron, ESRCH, POSIX_SPAWN_SETEXEC, PROC_PIDT_SHORTBSDINFO, PROC_PIDTBSDINFO, c_short,
    pid_t, posix_spawn, posix_spawnattr_init, posix_spawnattr_setflags, posix_spawnattr_t,
    proc_bsdinfo, proc_bsdshortinfo, proc_listallpids, proc_pidinfo,
};
use rustix::process::{Pid, getpid};

use super::family::Running;
use super::{NAME, STAGE};

// Apple does not document these two.
unsafe extern "C" {
    fn responsibility_spawnattrs_setdisclaim(
        attributes: *mut posix_spawnattr_t,
        disclaim: c_int,
    ) -> c_int;
    safe fn responsibility_get_pid_responsible_for_pid(id: pid_t) -> pid_t;
}

/// Makes this program responsible for itself, and so for all that it starts. For that it has to start
/// again, in the same process and with the same files.
pub fn take_charge(stage: &OsStr) -> io::Result<()> {
    if stage == "1" {
        start_again()?;
    }
    if responsible_for(getpid()) == Some(getpid()) {
        return Ok(());
    }
    let problem = "macOS does not tell which programs belong to an agent";
    Err(io::Error::other(problem))
}

/// Returns only when it fails.
fn start_again() -> io::Result<()> {
    let program = CString::new(env::current_exe()?.as_os_str().as_bytes())?;
    let name = CString::new(NAME)?;
    let arguments = [name.as_ptr().cast_mut(), ptr::null_mut()];
    let mut attributes: posix_spawnattr_t = ptr::null_mut();
    // SAFETY: Nothing else in this program uses its variables yet. The attributes are set up first,
    // and the list of arguments ends with a null pointer.
    unsafe {
        env::set_var(STAGE, "2");
        check(posix_spawnattr_init(&raw mut attributes))?;
        let flags = POSIX_SPAWN_SETEXEC as c_short;
        check(posix_spawnattr_setflags(&raw mut attributes, flags))?;
        check(responsibility_spawnattrs_setdisclaim(
            &raw mut attributes,
            1,
        ))?;
        check(posix_spawn(
            ptr::null_mut(),
            program.as_ptr(),
            ptr::null(),
            &raw const attributes,
            arguments.as_ptr(),
            *_NSGetEnviron(),
        ))
    }
}

fn check(code: c_int) -> io::Result<()> {
    match code {
        0 => Ok(()),
        code => Err(io::Error::from_raw_os_error(code)),
    }
}

fn responsible_for(id: Pid) -> Option<Pid> {
    // The answer is negative for the programs of other users.
    let responsible = responsibility_get_pid_responsible_for_pid(id.as_raw_pid());
    Pid::from_raw(responsible.max(0))
}

pub fn running() -> io::Result<Vec<Running>> {
    // SAFETY: Without a buffer, the function only counts.
    let count = unsafe { proc_listallpids(ptr::null_mut(), 0) };
    // Twice as many, because others can start in the meantime.
    let mut ids: Vec<pid_t> = vec![0; usize::try_from(count).unwrap_or(0) * 2];
    let size = c_int::try_from(size_of_val(ids.as_slice())).map_err(io::Error::other)?;
    // SAFETY: The buffer has this size.
    let count = unsafe { proc_listallpids(ids.as_mut_ptr().cast(), size) };
    if count <= 0 {
        return Err(io::Error::last_os_error());
    }
    ids.truncate(usize::try_from(count).unwrap_or(0));
    Ok(ids.into_iter().filter_map(program).collect())
}

/// Returns nothing for a program that has ended.
fn program(id: pid_t) -> Option<Running> {
    let (parent, group, start) = if let Some(info) = info::<proc_bsdinfo>(id) {
        let start = info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec;
        (info.pbi_ppid, info.pbi_pgid, start)
    } else {
        // macOS says less about the programs of other users, such as those that `sudo` starts.
        let info = info::<proc_bsdshortinfo>(id)?;
        (info.pbsi_ppid, info.pbsi_pgid, 0)
    };
    let id = Pid::from_raw(id)?;
    Some(Running {
        id,
        parent: Pid::from_raw(pid_t::try_from(parent).ok()?),
        group: Pid::from_raw(pid_t::try_from(group).ok()?),
        responsible: responsible_for(id),
        start,
    })
}

/// `waitid` does not help here: it also reports a program that is only stopped, and it learns of an
/// end later than the programs that this one has left behind.
pub fn has_ended(id: Pid) -> io::Result<bool> {
    if info::<proc_bsdshortinfo>(id.as_raw_pid()).is_some() {
        return Ok(false);
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(ESRCH) {
        return Ok(true);
    }
    Err(error)
}

/// What `proc_pidinfo` writes for a kind of request.
trait Info {
    const KIND: c_int;
}

impl Info for proc_bsdinfo {
    const KIND: c_int = PROC_PIDTBSDINFO;
}

impl Info for proc_bsdshortinfo {
    const KIND: c_int = PROC_PIDT_SHORTBSDINFO;
}

fn info<T: Info>(id: pid_t) -> Option<T> {
    let size = c_int::try_from(size_of::<T>()).ok()?;
    let mut info = MaybeUninit::<T>::uninit();
    // SAFETY: The buffer has this size, and it is read only when the kernel has filled all of it.
    unsafe {
        let written = proc_pidinfo(id, T::KIND, 0, info.as_mut_ptr().cast(), size);
        (written == size).then(|| info.assume_init())
    }
}
