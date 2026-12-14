use crate::gui::dragdrop::{DragDropBackend, DropAnswer, InboundDrop, InboundPointer};
use crate::gui::windows::mainwindow_imp::{create_data_object, same_drive};
use crate::gui::windows::windowsoverrides::request_repaint;
use eframe::egui;
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, HWND, POINT,
};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::{
    DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, TYMED_HGLOBAL,
};
use windows::Win32::System::Ole::{
    CF_HDROP, DoDragDrop, IDropSource, IDropSource_Impl, IDropTarget, IDropTarget_Impl,
    OleInitialize, ReleaseStgMedium,
};
use windows::Win32::System::Ole::{
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_MOVE, DROPEFFECT_NONE,
};
use windows::Win32::System::Ole::{RegisterDragDrop, RevokeDragDrop};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::Shell::DragQueryFileW;
use windows::Win32::UI::Shell::HDROP;
use windows::core::{BOOL, Error, HRESULT, Result, implement};

lazy_static::lazy_static! {
    static ref ACTIVE_SHARED: RwLock<Option<Arc<DropShared>>> = RwLock::new(None);
    static ref ACTIVE_HWND: RwLock<Option<isize>> = RwLock::new(None);
}

struct DropShared {
    drag_active: RwLock<bool>,
    inbound_drag_active: RwLock<bool>,
    scale_factor: RwLock<f32>,
    /// What an inbound drag is carrying, read once when it enters the window.
    inbound_sources: RwLock<Vec<PathBuf>>,
    /// Where its pointer is, in egui points. Kept after the drop until the
    /// window has taken the files, so that frame is drawn with the pointer
    /// where they were released.
    inbound_pos: RwLock<Option<egui::Pos2>>,
    pointer_left: AtomicBool,
    answer: RwLock<Option<DropAnswer>>,
    /// The effects the other program allows, as it passed them in.
    allowed: RwLock<DROPEFFECT>,
    dropped: Mutex<Option<InboundDrop>>,
    buttons_up_since: Mutex<Option<Instant>>,
}

/// How long every mouse button may be up before a drag that never said it
/// had ended is given up on. A drop is reported within a few milliseconds.
const ABANDONED_AFTER: Duration = Duration::from_millis(700);

impl DropShared {
    fn new() -> Self {
        Self {
            drag_active: RwLock::new(false),
            inbound_drag_active: RwLock::new(false),
            scale_factor: RwLock::new(1.0),
            inbound_sources: RwLock::new(Vec::new()),
            inbound_pos: RwLock::new(None),
            pointer_left: AtomicBool::new(false),
            answer: RwLock::new(None),
            allowed: RwLock::new(DROPEFFECT_COPY | DROPEFFECT_MOVE),
            dropped: Mutex::new(None),
            buttons_up_since: Mutex::new(None),
        }
    }

    fn end_inbound_drag(&self) {
        self.set_drag_active(false);
        self.set_inbound_drag_active(false);
        self.set_inbound_sources(Vec::new());
        self.set_inbound_pos(None);
        self.set_answer(None);
        self.pointer_left.store(true, Ordering::Relaxed);
    }

    /// A drag is ended by a call from the program it started in. One that
    /// crashed or was closed never makes that call, and the window would go
    /// on believing files are held over it, with the pointer pinned where
    /// they were last seen. No drag outlives its mouse button. Returns
    /// whether the drag is in that doubtful state: still claimed, nothing held.
    fn give_up_if_abandoned(&self) -> bool {
        let Ok(mut up_since) = self.buttons_up_since.lock() else {
            return false;
        };
        let held = self.is_inbound_drag_active()
            && [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
                .iter()
                .any(|button| unsafe { GetAsyncKeyState(button.0 as i32) } < 0);
        if !self.is_inbound_drag_active() || held {
            *up_since = None;
            return false;
        }
        match *up_since {
            Some(since) if since.elapsed() >= ABANDONED_AFTER => {
                *up_since = None;
                self.end_inbound_drag();
            }
            Some(_) => {}
            None => *up_since = Some(Instant::now()),
        }
        request_repaint();
        true
    }

    fn set_drag_active(&self, active: bool) {
        if let Ok(mut current) = self.drag_active.write() {
            *current = active;
        }
    }

    fn is_drag_active(&self) -> bool {
        self.drag_active.read().map(|v| *v).unwrap_or(false)
    }

    fn set_inbound_drag_active(&self, active: bool) {
        if let Ok(mut current) = self.inbound_drag_active.write() {
            *current = active;
        }
    }

    fn is_inbound_drag_active(&self) -> bool {
        self.inbound_drag_active.read().map(|v| *v).unwrap_or(false)
    }

    fn set_scale_factor(&self, scale_factor: f32) {
        if let Ok(mut current) = self.scale_factor.write() {
            *current = scale_factor.max(0.1);
        }
    }

    fn scale_factor(&self) -> f32 {
        self.scale_factor.read().map(|v| *v).unwrap_or(1.0).max(0.1)
    }

    fn set_inbound_sources(&self, sources: Vec<PathBuf>) {
        if let Ok(mut current) = self.inbound_sources.write() {
            *current = sources;
        }
    }

    fn carries_files(&self) -> bool {
        self.inbound_sources.read().map(|sources| !sources.is_empty()).unwrap_or(false)
    }

    fn set_inbound_pos(&self, pos: Option<egui::Pos2>) {
        if let Ok(mut current) = self.inbound_pos.write() {
            *current = pos;
        }
    }

    fn set_answer(&self, answer: Option<DropAnswer>) {
        if let Ok(mut current) = self.answer.write() {
            *current = answer;
        }
    }

    fn set_allowed(&self, allowed: DROPEFFECT) {
        if let Ok(mut current) = self.allowed.write() {
            *current = allowed;
        }
    }

    fn copy_only(&self) -> bool {
        self.allowed
            .read()
            .map(|allowed| allowed.0 & DROPEFFECT_MOVE.0 == 0)
            .unwrap_or(false)
    }

    /// The cursor for the drag: a move when everything carried is on the
    /// target's own drive, otherwise the copy it will be. Until a frame has
    /// said where a drop would go it is shown as a copy.
    fn effect(&self) -> DROPEFFECT {
        let (Ok(sources), Ok(answer)) = (self.inbound_sources.read(), self.answer.read()) else {
            return DROPEFFECT_NONE;
        };
        if sources.is_empty() {
            return DROPEFFECT_NONE;
        }
        let wanted = match answer.as_ref() {
            None => DROPEFFECT_COPY,
            Some(DropAnswer::Refused) => return DROPEFFECT_NONE,
            Some(DropAnswer::Folder(target)) => {
                if sources.iter().all(|source| same_drive(source, target)) {
                    DROPEFFECT_MOVE
                } else {
                    DROPEFFECT_COPY
                }
            }
        };
        let allowed = self.allowed.read().map(|a| *a).unwrap_or(DROPEFFECT_COPY);
        pick_effect(wanted, allowed)
    }
}

/// Windows keeps only what the source allows of the effect a target
/// answers, so asking a copy-only program (a browser, a mail client) for a
/// move would refuse the drop outright. Whichever of the two it does allow
/// is what the drop becomes.
fn pick_effect(wanted: DROPEFFECT, allowed: DROPEFFECT) -> DROPEFFECT {
    [wanted, DROPEFFECT_COPY, DROPEFFECT_MOVE]
        .into_iter()
        .find(|effect| allowed.0 & effect.0 != 0)
        .unwrap_or(DROPEFFECT_NONE)
}

#[implement(IDropSource)]
struct FileDropSource;

impl IDropSource_Impl for FileDropSource_Impl {
    fn QueryContinueDrag(&self, fescapepressed: BOOL, grfkeystate: MODIFIERKEYS_FLAGS) -> HRESULT {
        if fescapepressed.as_bool() {
            return DRAGDROP_S_CANCEL;
        }

        if !grfkeystate.contains(MK_LBUTTON) {
            return DRAGDROP_S_DROP;
        }

        HRESULT(0)
    }

    fn GiveFeedback(&self, _dweffect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

#[implement(IDropTarget)]
struct WindowDropTarget;

fn active_shared() -> Option<Arc<DropShared>> {
    ACTIVE_SHARED.read().ok().and_then(|shared| shared.clone())
}

fn active_hwnd() -> Option<HWND> {
    ACTIVE_HWND
        .read()
        .ok()
        .and_then(|hwnd| hwnd.map(|raw| HWND(raw as *mut core::ffi::c_void)))
}

fn client_pos(pt: windows::Win32::Foundation::POINTL) -> Option<egui::Pos2> {
    let shared = active_shared()?;
    let hwnd = active_hwnd()?;
    let scale = shared.scale_factor();
    let mut client_pt = POINT { x: pt.x, y: pt.y };
    unsafe {
        if !ScreenToClient(hwnd, &mut client_pt).as_bool() {
            return None;
        }
    }
    Some(egui::pos2(client_pt.x as f32 / scale, client_pt.y as f32 / scale))
}

impl IDropTarget_Impl for WindowDropTarget_Impl {
    fn DragEnter(
        &self,
        pdataobj: windows::core::Ref<'_, IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        pt: &windows::Win32::Foundation::POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        let mut effect = DROPEFFECT_NONE;
        if let Some(shared) = active_shared() {
            shared.set_allowed(unsafe { *pdweffect });
            shared.set_inbound_sources(read_paths_from_data_object(pdataobj).unwrap_or_default());
            shared.set_answer(None);
            if shared.carries_files() {
                shared.set_drag_active(true);
                shared.set_inbound_drag_active(true);
                shared.set_inbound_pos(client_pos(*pt));
            }
            effect = shared.effect();
        }
        request_repaint();
        unsafe {
            *pdweffect = effect;
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        pt: &windows::Win32::Foundation::POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        let mut effect = DROPEFFECT_NONE;
        if let Some(shared) = active_shared() {
            shared.set_allowed(unsafe { *pdweffect });
            if shared.carries_files() {
                shared.set_inbound_pos(client_pos(*pt));
            }
            effect = shared.effect();
        }
        request_repaint();
        unsafe {
            *pdweffect = effect;
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        if let Some(shared) = active_shared() {
            shared.end_inbound_drag();
        }
        request_repaint();
        Ok(())
    }

    fn Drop(
        &self,
        pdataobj: windows::core::Ref<'_, IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        pt: &windows::Win32::Foundation::POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        // Always a copy as far as the other program is told, also when the
        // files are about to be moved: the move is this app's own to finish,
        // and a source that hears "moved" may delete what it handed over.
        let allowed = unsafe { *pdweffect };
        unsafe {
            *pdweffect = if allowed.0 & DROPEFFECT_COPY.0 != 0 {
                DROPEFFECT_COPY
            } else {
                DROPEFFECT_NONE
            };
        }
        request_repaint();
        let Some(shared) = active_shared() else {
            return Ok(());
        };
        shared.set_allowed(allowed);
        let copy_only = shared.copy_only();
        let sources = read_paths_from_data_object(pdataobj);
        shared.set_drag_active(false);
        shared.set_inbound_drag_active(false);
        shared.set_inbound_sources(Vec::new());
        shared.set_answer(None);

        let sources = sources?;
        shared.set_inbound_pos(client_pos(*pt));
        if let Ok(mut dropped) = shared.dropped.lock() {
            *dropped = Some(InboundDrop { sources, copy_only });
        }
        Ok(())
    }
}

fn read_paths_from_data_object(
    data_object: windows::core::Ref<'_, IDataObject>,
) -> Result<Vec<PathBuf>> {
    unsafe {
        let data_object = data_object.unwrap();
        let format = FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };

        let mut medium: STGMEDIUM = data_object.GetData(&format)?;
        if medium.tymed != TYMED_HGLOBAL.0 as u32 {
            ReleaseStgMedium(&mut medium);
            return Err(Error::from(HRESULT(0x80004005u32 as i32)));
        }

        let hdrop = HDROP(medium.u.hGlobal.0);
        let count = DragQueryFileW(hdrop, 0xFFFFFFFF, None);
        let mut paths = Vec::with_capacity(count as usize);

        for i in 0..count {
            let len = DragQueryFileW(hdrop, i, None);
            if len == 0 {
                continue;
            }

            let mut buf = vec![0u16; (len + 1) as usize];
            let copied = DragQueryFileW(hdrop, i, Some(&mut buf));
            if copied > 0 {
                paths.push(PathBuf::from(String::from_utf16_lossy(
                    &buf[..copied as usize],
                )));
            }
        }

        ReleaseStgMedium(&mut medium);
        Ok(paths)
    }
}

pub struct WindowsDragDropBackend {
    hwnd: Option<HWND>,
    shared: Arc<DropShared>,
    drop_target: Option<IDropTarget>,
}

impl WindowsDragDropBackend {
    pub fn new(hwnd: Option<HWND>) -> Self {
        let shared = Arc::new(DropShared::new());
        if let Ok(mut active) = ACTIVE_SHARED.write() {
            *active = Some(shared.clone());
        }
        if let Ok(mut active) = ACTIVE_HWND.write() {
            *active = hwnd.map(|h| h.0 as isize);
        }

        let drop_target = hwnd.and_then(|hwnd| {
            let target: IDropTarget = WindowDropTarget.into();

            // winit would do both of these itself, with a drop target that
            // reports no pointer position; `main.rs` turns that off so this
            // one can be registered. Dragging out needs OLE initialised too.
            unsafe {
                let _ = OleInitialize(None);
                match RegisterDragDrop(hwnd, &target) {
                    Ok(()) => Some(target),
                    Err(e) => {
                        eprintln!("Failed to register the drop target: {e}");
                        None
                    }
                }
            }
        });

        Self {
            hwnd,
            shared,
            drop_target,
        }
    }

    pub fn uninstall(&mut self) {
        if let Some(hwnd) = self.hwnd.take() {
            let _ = unsafe { RevokeDragDrop(hwnd) };
        }
        self.drop_target = None;
        if let Ok(mut active) = ACTIVE_SHARED.write() {
            *active = None;
        }
        if let Ok(mut active) = ACTIVE_HWND.write() {
            *active = None;
        }
    }
}

impl Drop for WindowsDragDropBackend {
    fn drop(&mut self) {
        self.uninstall();
    }
}

impl DragDropBackend for WindowsDragDropBackend {
    fn begin_file_drag(&self, paths: &[PathBuf]) -> bool {
        if paths.is_empty() {
            return false;
        }

        let Some(data_object) = create_data_object(paths) else {
            return false;
        };

        let drop_source: IDropSource = FileDropSource.into();
        let mut effect = DROPEFFECT(0);
        self.shared.set_drag_active(true);
        let result = unsafe {
            DoDragDrop(
                &data_object,
                &drop_source,
                DROPEFFECT_COPY | DROPEFFECT_MOVE,
                &mut effect,
            )
        };
        self.shared.set_drag_active(false);

        result.is_ok()
    }

    fn is_drag_active(&self) -> bool {
        self.shared.is_drag_active()
    }

    fn is_inbound_drag_active(&self) -> bool {
        self.shared.is_inbound_drag_active()
    }

    fn set_scale_factor(&self, scale_factor: f32) {
        self.shared.set_scale_factor(scale_factor);
    }

    fn inbound_pointer(&self) -> Option<InboundPointer> {
        let doubtful = self.shared.give_up_if_abandoned();
        if !doubtful
            && let Some(pos) = self.shared.inbound_pos.read().ok().and_then(|pos| *pos)
        {
            return Some(InboundPointer::At(pos));
        }
        self.shared
            .pointer_left
            .swap(false, Ordering::Relaxed)
            .then_some(InboundPointer::Left)
    }

    fn set_drop_answer(&self, answer: DropAnswer) {
        self.shared.set_answer(Some(answer));
    }

    fn take_drop(&self) -> Option<InboundDrop> {
        let dropped = self.shared.dropped.lock().ok()?.take()?;
        self.shared.set_inbound_pos(None);
        Some(dropped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_only_source_is_answered_with_a_copy() {
        let both = DROPEFFECT_COPY | DROPEFFECT_MOVE;
        assert_eq!(pick_effect(DROPEFFECT_MOVE, both), DROPEFFECT_MOVE);
        assert_eq!(pick_effect(DROPEFFECT_COPY, both), DROPEFFECT_COPY);
        assert_eq!(pick_effect(DROPEFFECT_MOVE, DROPEFFECT_COPY), DROPEFFECT_COPY);
        assert_eq!(pick_effect(DROPEFFECT_COPY, DROPEFFECT_MOVE), DROPEFFECT_MOVE);
        assert_eq!(pick_effect(DROPEFFECT_MOVE, DROPEFFECT_NONE), DROPEFFECT_NONE);
    }
}
