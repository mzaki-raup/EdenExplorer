use eframe::egui;
use std::path::{Path, PathBuf};

/// Where the pointer of a drag from another program is. The window gets no
/// mouse messages while such a drag is over it, so the drop target reports
/// the position and each frame is told about it as if the mouse had moved.
pub enum InboundPointer {
    At(egui::Pos2),
    Left,
}

/// What releasing an inbound drag right now would do; it decides the cursor.
pub enum DropAnswer {
    Folder(PathBuf),
    Refused,
}

/// Files another program's drag released over the window.
pub struct InboundDrop {
    pub sources: Vec<PathBuf>,
    /// The program offered them to be copied only: moving would delete
    /// something it never agreed to give up.
    pub copy_only: bool,
}

pub trait DragDropBackend {
    fn begin_file_drag(&self, paths: &[PathBuf]) -> bool;
    fn is_drag_active(&self) -> bool;
    fn is_inbound_drag_active(&self) -> bool;
    fn set_scale_factor(&self, scale_factor: f32);
    fn inbound_pointer(&self) -> Option<InboundPointer>;
    fn set_drop_answer(&self, answer: DropAnswer);
    /// The files released over the window since the last call.
    fn take_drop(&self) -> Option<InboundDrop>;
}

fn drop_hover_id() -> egui::Id {
    egui::Id::new("inbound_drop_hover")
}

/// Called by whatever is under the pointer during a drag - a folder row, a
/// breadcrumb, a tab, a sidebar folder, a pane - to say which folder a drop
/// there belongs to. The window reads it back once everything is drawn.
pub fn note_drop_hover(ctx: &egui::Context, folder: &Path) {
    ctx.data_mut(|data| data.insert_temp(drop_hover_id(), folder.to_path_buf()));
}

pub fn take_drop_hover(ctx: &egui::Context) -> Option<PathBuf> {
    ctx.data_mut(|data| data.remove_temp(drop_hover_id()))
}
