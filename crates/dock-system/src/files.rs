//! What can be done with a file, as the folders of Windows do it.

use std::{
    cell::RefCell,
    mem::size_of,
    path::{Path, PathBuf},
};

use windows::{
    Win32::{
        Foundation::{E_ABORT, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::{
            Com::{
                CLSCTX_ALL, CLSCTX_INPROC_SERVER, CoCreateInstance, DVASPECT_CONTENT, FORMATETC, IDataObject,
                STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
            },
            DataExchange::RegisterClipboardFormatW,
            LibraryLoader::GetModuleHandleW,
            Memory::*,
            Ole::*,
        },
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{Error, GUID, HRESULT, HSTRING, Interface, PCSTR, PCWSTR, Ref, Result, implement, w},
};

use crate::{actions::let_others_front, com::aside, log, programs::take};

fn item(file: &Path) -> Result<IShellItem> {
    // SAFETY: A plain call with a text that outlives it.
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(file), None) }
}

/// A file as the shell handles it.
pub(crate) fn part_of<T: Interface>(file: &Path, which: &GUID) -> Result<T> {
    // SAFETY: A plain call.
    unsafe { item(file)?.BindToHandler(None, which) }
}

/// These files as the shell hands them on, from whatever folders. Those that are gone are left
/// out.
pub(crate) fn bundle(files: &[PathBuf]) -> Result<IDataObject> {
    // SAFETY: Every list is given back once Windows has read it.
    unsafe {
        let lists: Vec<_> = files.iter().map(|file| ILCreateFromPathW(&HSTRING::from(file.as_path()))).collect();
        let there: Vec<_> = lists.iter().filter(|list| !list.is_null()).map(|list| list.cast_const()).collect();
        let all = SHCreateShellItemArrayFromIDLists(&there);
        lists.iter().for_each(|list| ILFree(Some(*list)));
        all?.BindToHandler(None, &BHID_DataObject)
    }
}

/// Does `work` with drag, drop and the clipboard at hand.
pub(crate) fn with_ole(name: &'static str, work: impl FnOnce() -> Result<()> + Send + 'static) {
    aside(name, move || {
        // SAFETY: Balanced calls on this thread.
        unsafe {
            if let Err(e) = OleInitialize(None).and_then(|()| work()) {
                log!("{name}: Windows could not do it: {:#x}", e.code().0);
            }
            OleUninitialize();
        }
    });
}

/// Has the user choose a folder. `done` hears on another thread which one it is, if any.
pub fn pick_folder(title: &str, done: impl FnOnce(Option<PathBuf>) + Send + 'static) {
    let title = HSTRING::from(title);
    let_others_front();
    aside("folder", move || {
        // SAFETY: Plain COM calls on this thread; what Windows made is freed.
        let pick = || unsafe {
            let ask: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            ask.SetOptions(ask.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_DONTADDTORECENT)?;
            ask.SetTitle(&title)?;
            // Fails if the user wants none.
            ask.Show(None)?;
            Ok::<_, Error>(PathBuf::from(take(ask.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?)))
        };
        done(pick().ok());
    });
}

/// Puts files on the clipboard: to be moved where they are pasted if they are `cut`.
pub fn take_files(files: Vec<PathBuf>, cut: bool) {
    with_ole("clipboard", move || put_on_clipboard(&files, cut));
}

fn put_on_clipboard(files: &[PathBuf], cut: bool) -> Result<()> {
    let data = bundle(files)?;
    let effect = if cut { DROPEFFECT_MOVE } else { DROPEFFECT_COPY | DROPEFFECT_LINK };
    // SAFETY: The memory holds the number that is written into it, and belongs to `data` once
    // that took it.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, size_of::<u32>())?;
        let start = GlobalLock(memory).cast::<u32>();
        if !start.is_null() {
            start.write(effect.0);
            let _ = GlobalUnlock(memory);
        }
        let format = FORMATETC {
            cfFormat: RegisterClipboardFormatW(CFSTR_PREFERREDDROPEFFECT) as u16,
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
            ..Default::default()
        };
        let medium =
            STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: memory }, ..Default::default() };
        data.SetData(&format, &medium, true)?;
        OleSetClipboard(&data)?;
        // It stays when this thread is gone.
        OleFlushClipboard()
    }
}

/// Lets the user choose what opens a file.
pub fn choose_program(file: &Path) {
    let file = HSTRING::from(file);
    aside("open with", move || {
        let about = OPENASINFO {
            pcszFile: PCWSTR(file.as_ptr()),
            oaifInFlags: OAIF_EXEC | OAIF_ALLOW_REGISTRATION,
            ..Default::default()
        };
        // SAFETY: The text outlives the call. It also fails when the user changes their mind.
        let _ = unsafe { SHOpenWithDialog(None, &about) };
    });
}

/// Shows what Windows knows about a file.
pub fn show_properties(file: &Path) {
    let file = HSTRING::from(file);
    aside("properties", move || {
        // SAFETY: The text outlives the call.
        let shown = unsafe { SHObjectProperties(None, SHOP_FILEPATH, PCWSTR(file.as_ptr()), PCWSTR::null()) };
        if !shown.as_bool() {
            log!("properties: Windows does not show them");
        }
    });
}

fn change(does: impl FnOnce(&IFileOperation) -> Result<()>) -> Result<()> {
    // SAFETY: Plain calls.
    unsafe {
        let work: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        work.SetOperationFlags(FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOFX_ADDUNDORECORD | FOFX_RECYCLEONDELETE)?;
        does(&work)?;
        work.PerformOperations()?;
        if work.GetAnyOperationsAborted()?.as_bool() { Err(E_ABORT.into()) } else { Ok(()) }
    }
}

/// Puts a file into the recycle bin. Fails, and leaves it, where there is none. The calling
/// thread needs COM.
pub fn recycle(file: &Path) -> Result<()> {
    let item = item(file)?;
    // SAFETY: Plain calls.
    change(|work| unsafe { work.DeleteItem(&item, &IFileOperationProgressSink::from(OnlyRecycle)) })
}

/// Gives a file another name. The calling thread needs COM.
pub fn rename(file: &Path, name: &str) -> Result<()> {
    let item = item(file)?;
    // SAFETY: Plain calls.
    change(|work| unsafe { work.RenameItem(&item, &HSTRING::from(name), None) })
}

/// Stops what would delete a file for good.
#[implement(IFileOperationProgressSink)]
struct OnlyRecycle;

impl IFileOperationProgressSink_Impl for OnlyRecycle_Impl {
    fn PreDeleteItem(&self, flags: u32, _: Ref<'_, IShellItem>) -> Result<()> {
        // Windows says so before it touches the file.
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 { Err(E_ABORT.into()) } else { Ok(()) }
    }
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<'_, IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostRenameItem(
        &self,
        _: u32,
        _: Ref<'_, IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<'_, IShellItem>,
    ) -> Result<()> {
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, _: Ref<'_, IShellItem>, _: Ref<'_, IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostMoveItem(
        &self,
        _: u32,
        _: Ref<'_, IShellItem>,
        _: Ref<'_, IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<'_, IShellItem>,
    ) -> Result<()> {
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, _: Ref<'_, IShellItem>, _: Ref<'_, IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostCopyItem(
        &self,
        _: u32,
        _: Ref<'_, IShellItem>,
        _: Ref<'_, IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<'_, IShellItem>,
    ) -> Result<()> {
        Ok(())
    }
    fn PostDeleteItem(&self, _: u32, _: Ref<'_, IShellItem>, _: HRESULT, _: Ref<'_, IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<'_, IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostNewItem(
        &self,
        _: u32,
        _: Ref<'_, IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Ref<'_, IShellItem>,
    ) -> Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}

thread_local! {
    /// The menu that is open on this thread draws some of its entries itself.
    static DRAWS: RefCell<Option<IContextMenu3>> = const { RefCell::new(None) };
}

/// Opens the menu that Windows itself has for a file, at the pointer.
pub fn show_menu(file: &Path) {
    let file = file.to_path_buf();
    with_ole("menu", move || {
        let menu: IContextMenu = part_of(&file, &BHID_SFUIObject)?;
        let class = w!("TaskbarDockMenu");
        // SAFETY: The window and the menu live on this thread and go at the end. The one entry
        // that is chosen is one of those the menu made.
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(draws),
                lpszClassName: class,
                hInstance: instance,
                ..Default::default()
            });
            let (style, mut at) = (WS_POPUP, POINT::default());
            GetCursorPos(&mut at)?;
            let owner = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class,
                None,
                style,
                at.x,
                at.y,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )?;
            let list = CreatePopupMenu()?;
            let done = (|| {
                menu.QueryContextMenu(list, 0, 1, 0x7fff, CMF_NORMAL | CMF_EXPLORE).ok()?;
                DRAWS.set(menu.cast().ok());
                let _ = SetForegroundWindow(owner);
                let chosen = TrackPopupMenuEx(list, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, at.x, at.y, owner, None).0;
                DRAWS.take();
                if chosen == 0 {
                    return Ok(());
                }
                let what = CMINVOKECOMMANDINFO {
                    cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
                    hwnd: owner,
                    // A number in place of a name.
                    lpVerb: PCSTR((chosen - 1) as usize as *const u8),
                    nShow: SW_SHOWNORMAL.0,
                    ..Default::default()
                };
                menu.InvokeCommand(&what)
            })();
            let _ = DestroyMenu(list);
            let _ = DestroyWindow(owner);
            // What was copied there stays when this thread is gone.
            let _ = OleFlushClipboard();
            done
        }
    });
}

unsafe extern "system" fn draws(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if matches!(msg, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR)
        && let Some(menu) = DRAWS.with_borrow(Clone::clone)
    {
        let mut answer = LRESULT(0);
        // SAFETY: Passed on as it came.
        if unsafe { menu.HandleMenuMsg2(msg, wparam, lparam, Some(&mut answer)) }.is_ok() {
            return answer;
        }
    }
    // SAFETY: The rest is for Windows.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

    use super::*;

    #[test]
    fn a_file_gets_another_name_and_never_that_of_another_one() {
        // SAFETY: COM stays for the life of this test's thread.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
        let dir = std::env::temp_dir().join(format!("dock-tên-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (old, new) = (dir.join("cũ.txt"), dir.join("mới.txt"));
        fs::write(&old, "x").unwrap();
        rename(&old, "mới.txt").unwrap();
        assert!(!old.exists() && new.exists());
        assert!(rename(&dir.join("không có"), "a").is_err());
        fs::remove_file(new).and_then(|()| fs::remove_dir(dir)).unwrap();
    }

    #[test]
    fn nothing_is_deleted_that_does_not_go_into_the_recycle_bin() {
        let sink = IFileOperationProgressSink::from(OnlyRecycle);
        // SAFETY: Plain calls.
        unsafe {
            assert!(sink.PreDeleteItem(0, None).is_err());
            assert!(sink.PreDeleteItem(TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32, None).is_ok());
        }
    }
}
