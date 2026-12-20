//! Files by name, from the index Windows keeps anyway, and the documents that were opened last.
//! Nothing is scanned or stored here. The connection to the index only lives while somebody searches.

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::SystemTime;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Search::*;
use windows::core::{GUID, HSTRING, Interface, PCWSTR, Result};

#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub name: String,
    /// Folder it lies in.
    pub place: String,
    /// What to open: the file, or the shortcut Windows made for it.
    pub path: String,
    pub folder: bool,
}

const LIMIT: usize = 14;
/// Characters per path, terminator included.
const ROOM: usize = 520;
/// The default dialect of a command, which is SQL for this provider.
const DIALECT: GUID = GUID::from_u128(0xc8b521fb_5cf3_11ce_ade5_00aa0044773d);

#[repr(C)]
struct Row {
    status: u32,
    path: [u16; ROOM],
}

thread_local! {
    static SESSION: RefCell<Option<IDBCreateCommand>> = const { RefCell::new(None) };
}

fn connect() -> Result<IDBCreateCommand> {
    unsafe {
        let init: IDataInitialize = CoCreateInstance(&MSDAINITIALIZE, None, CLSCTX_INPROC_SERVER)?;
        let text = HSTRING::from("Provider=Search.CollatorDSO;Extended Properties=\"Application=Windows\"");
        let mut source = None;
        init.GetDataSource(None, CLSCTX_INPROC_SERVER.0, PCWSTR(text.as_ptr()), &IDBInitialize::IID, &mut source)?;
        let source: IDBInitialize = source.ok_or_else(windows::core::Error::empty)?.cast()?;
        source.Initialize()?;
        source.cast::<IDBCreateSession>()?.CreateSession(None, &IDBCreateCommand::IID)?.cast()
    }
}

/// The condition for every word: some word of the name starts with it. Only letters and digits get
/// through, so a query can never become part of the command.
fn condition(query: &str) -> Option<String> {
    let words: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(6)
        .map(|w| format!("CONTAINS(System.FileName, '\"{w}*\"')"))
        .collect();
    (!words.is_empty()).then(|| words.join(" AND "))
}

fn run(session: &IDBCreateCommand, condition: &str) -> Result<Vec<String>> {
    let sql = format!(
        "SELECT TOP {LIMIT} System.ItemPathDisplay FROM SystemIndex WHERE SCOPE='file:' AND {condition} \
         AND NOT System.ItemPathDisplay LIKE '%\\AppData\\%' AND NOT System.ItemPathDisplay LIKE '%\\.%' \
         AND NOT System.ItemPathDisplay LIKE '%\\node_modules\\%' AND System.FileExtension <> '.lnk' \
         ORDER BY System.DateModified DESC"
    );
    let mut out = Vec::new();
    unsafe {
        let command: ICommandText = session.CreateCommand(None, &ICommandText::IID)?.cast()?;
        command.SetCommandText(&DIALECT, &HSTRING::from(sql))?;
        let mut rows = None;
        command.Execute(None, &IRowset::IID, None, None, Some(&mut rows))?;
        let Some(rows) = rows else { return Ok(out) };
        let rows: IRowset = rows.cast()?;
        let accessor: IAccessor = rows.cast()?;
        let binding = DBBINDING {
            iOrdinal: 1,
            obValue: std::mem::offset_of!(Row, path),
            obStatus: std::mem::offset_of!(Row, status),
            dwPart: (DBPART_VALUE.0 | DBPART_STATUS.0) as u32,
            cbMaxLen: ROOM * 2,
            wType: DBTYPE_WSTR.0 as u16,
            ..Default::default()
        };
        let mut handle = HACCESSOR::default();
        accessor.CreateAccessor(DBACCESSOR_ROWDATA.0 as u32, 1, &binding, size_of::<Row>(), &mut handle, None)?;
        let mut space = [0usize; LIMIT];
        loop {
            let mut n = 0;
            let mut list = [space.as_mut_ptr()];
            let more = rows.GetNextRows(0, 0, &mut n, &mut list);
            for h in &space[..n.min(LIMIT)] {
                let mut row = Row { status: 0, path: [0; ROOM] };
                if rows.GetData(*h, handle, &mut row as *mut _ as _).is_ok() && row.status == 0 {
                    out.push(crate::utils::from_wide(&row.path));
                }
            }
            if n > 0 {
                let _ =
                    rows.ReleaseRows(n, space.as_ptr(), std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut());
            }
            if more.is_err() || n == 0 || out.len() >= LIMIT {
                break;
            }
        }
        let _ = accessor.ReleaseAccessor(handle, None);
    }
    Ok(out)
}

fn describe(path: String) -> Option<File> {
    let p = PathBuf::from(&path);
    let name = p.file_name()?.to_string_lossy().into_owned();
    let place = p.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
    Some(File { name, place, folder: p.is_dir(), path })
}

/// Files whose name contains words that start like the query, newest first. Blocks, belongs on a
/// worker thread.
pub fn search(query: &str) -> Vec<File> {
    let Some(condition) = condition(query) else { return Vec::new() };
    SESSION.with_borrow_mut(|s| {
        for _ in 0..2 {
            if s.is_none() {
                *s = connect().map_err(|e| crate::utils::log::warn(format!("search index: {}", e.message()))).ok();
            }
            match s.as_ref().map(|c| run(c, &condition)) {
                Some(Ok(list)) => return list.into_iter().filter_map(describe).collect(),
                // The search service may have been restarted since the last query.
                Some(Err(_)) => *s = None,
                None => break,
            }
        }
        Vec::new()
    })
}

/// Lets go of the index. Has to run on the thread that searched.
pub fn release() {
    SESSION.with_borrow_mut(|s| *s = None);
}

/// Documents from the list Windows keeps for its own menus, newest first.
pub fn recent(max: usize) -> Vec<File> {
    let Some(dir) = std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Microsoft\\Windows\\Recent")) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut all: Vec<(SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    all.sort_by_key(|(t, _)| std::cmp::Reverse(*t));
    let mut out: Vec<File> = Vec::new();
    for (_, link) in all.into_iter().take(60) {
        let Some(target) = crate::platform::apps::link_target(&link) else { continue };
        // Folders and files that are gone do not help anybody to continue their work.
        let p = PathBuf::from(&target);
        if !p.is_file() || out.iter().any(|f| f.path.eq_ignore_ascii_case(&target)) {
            continue;
        }
        out.extend(describe(target));
        if out.len() >= max {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_cannot_leave_their_quotes() {
        assert_eq!(condition("re' OR 1=1 --\"*").unwrap().matches('\'').count(), 2 * 4);
        assert_eq!(condition("  '\"%_ "), None);
        assert_eq!(
            condition("über uns").unwrap(),
            "CONTAINS(System.FileName, '\"über*\"') AND CONTAINS(System.FileName, '\"uns*\"')"
        );
    }

    /// Needs the search service of Windows. Prints numbers only.
    #[test]
    #[ignore]
    fn the_index_answers() {
        unsafe {
            let _ =
                windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        for q in ["re", "readme", "a", "zzqqxx"] {
            let t = std::time::Instant::now();
            println!("{q}: {} files in {:?}", search(q).len(), t.elapsed());
        }
        let t = std::time::Instant::now();
        println!("recent: {} in {:?}", recent(8).len(), t.elapsed());
        release();
    }
}
