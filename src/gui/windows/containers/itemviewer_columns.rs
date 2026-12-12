use crate::core::fs::FileItem;
use crate::core::audio::AudioPreviewService;
use crate::core::preview::PreviewService;
use crate::core::video::VideoPreviewService;
use crate::gui::i18n::I18n;
use crate::gui::icons::IconCache;
use crate::gui::theme::ThemePalette;
use crate::gui::utils::truncate_item_text;
use crate::gui::windows::containers::enums::ItemViewerAction;
use crate::gui::windows::containers::itemviewer_helper::{
    BLOCKING_MODAL_MEMORY_ID, draw_empty_folder_context_menu, handle_context_menu_actions,
    handle_editing_file_name,
};
use crate::gui::windows::containers::itemviewer_preview::{PREVIEW_PANE_WIDTH, draw_preview_pane};
use crate::gui::windows::containers::structs::{
    ColumnEntry, ColumnItem, ColumnLoad, ColumnsViewState, LOADING_WORTH_SAYING, ExplorerState, FindInPreviewState, RenameState,
    TagsState,
};
use crate::gui::windows::structs::SettingsWindow;
use eframe::egui;
use egui::containers::{Popup, PopupCloseBehavior};
use egui_extras::{Size, StripBuilder};
use egui_phosphor::regular;
use std::collections::HashSet;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::HWND;

const MIN_COLUMN_WIDTH: f32 = 180.0;
const MAX_COLUMN_WIDTH: f32 = 420.0;
const ROW_HEIGHT: f32 = 22.0;

/// macOS Finder-style column browser: each folder you click opens another column
/// to its right showing that folder's contents. Single-clicking a folder drills
/// into it immediately; files just get selected on a single click and need a
/// double-click to open (matching the rest of the app).
#[allow(clippy::too_many_arguments)]
pub fn draw_columns_view(
    ui: &mut egui::Ui,
    i18n: &I18n,
    columns_state: &mut ColumnsViewState,
    current_dir: &Path,
    show_hidden_files_folders: bool,
    // Whether this is the pane the user is working in - a split draws this
    // view once per pane, each with its own columns, so only the focused
    // one may act on a keypress.
    is_focused: bool,
    icon_cache: &IconCache,
    palette: &ThemePalette,
    explorer_state: &mut ExplorerState,
    tags_state: &mut TagsState,
    settings_window: &mut SettingsWindow,
    hwnd: Option<HWND>,
    paste_enabled: bool,
    clipboard_set: &HashSet<PathBuf>,
    is_cut_mode: bool,
    rename_state: &mut Option<RenameState>,
) -> Option<ItemViewerAction> {
    draw_columns_core(
        ui,
        i18n,
        columns_state,
        current_dir,
        show_hidden_files_folders,
        icon_cache,
        palette,
        None,
        is_focused,
        explorer_state,
        tags_state,
        settings_window,
        hwnd,
        paste_enabled,
        clipboard_set,
        is_cut_mode,
        rename_state,
    )
}

/// The column browser, plus a preview pane on the right showing the content of
/// whichever file is currently selected (if it's previewable).
#[allow(clippy::too_many_arguments)]
pub fn draw_column_preview_view(
    ui: &mut egui::Ui,
    i18n: &I18n,
    columns_state: &mut ColumnsViewState,
    current_dir: &Path,
    show_hidden_files_folders: bool,
    is_focused: bool,
    preview_service: &mut PreviewService,
    video_service: &mut VideoPreviewService,
    audio_service: &mut AudioPreviewService,
    find_in_preview: &mut FindInPreviewState,
    icon_cache: &IconCache,
    palette: &ThemePalette,
    explorer_state: &mut ExplorerState,
    tags_state: &mut TagsState,
    settings_window: &mut SettingsWindow,
    hwnd: Option<HWND>,
    paste_enabled: bool,
    clipboard_set: &HashSet<PathBuf>,
    is_cut_mode: bool,
    rename_state: &mut Option<RenameState>,
) -> Option<ItemViewerAction> {
    preview_service.pump(ui.ctx());

    // Switching into this layout with a file already selected in whichever
    // layout came before previews it straight away, instead of an empty pane
    // until something here is clicked - the same hand-off
    // `sync_preview_selection` does for the other two preview layouts. The
    // item is looked up in the deepest column rather than stat-ed, so this
    // costs no syscall, and either branch leaves a mark that stops it from
    // running again on the next frame.
    if columns_state.selected_file.is_none()
        && columns_state.keyboard_selection.is_none()
        && explorer_state.selected_paths.len() == 1
        && let Some(selected) = explorer_state.selected_paths.iter().next()
        && let Some(item) = columns_state
            .columns
            .last()
            .and_then(|column| column.items.iter().find(|item| &item.path == selected))
    {
        columns_state.keyboard_selection = Some(item.path.clone());
        if !item.is_dir {
            columns_state.selected_file = Some(item.path.clone());
            preview_service.request(&item.path);
        }
    }

    let mut action = None;

    StripBuilder::new(ui)
        .size(Size::remainder())
        .size(Size::exact(PREVIEW_PANE_WIDTH))
        .horizontal(|mut strip| {
            strip.cell(|ui| {
                action = draw_columns_core(
                    ui,
                    i18n,
                    columns_state,
                    current_dir,
                    show_hidden_files_folders,
                    icon_cache,
                    palette,
                    Some(preview_service),
                    is_focused,
                    explorer_state,
                    tags_state,
                    settings_window,
                    hwnd,
                    paste_enabled,
                    clipboard_set,
                    is_cut_mode,
                    rename_state,
                );
            });

            strip.cell(|ui| {
                let divider_rect = ui.max_rect();
                ui.painter().vline(
                    divider_rect.left(),
                    divider_rect.y_range(),
                    egui::Stroke::new(1.5, palette.borders_default),
                );
                draw_preview_pane(
                    ui,
                    i18n,
                    preview_service,
                    video_service,
                    audio_service,
                    find_in_preview,
                    columns_state.selected_file.as_deref(),
                    palette,
                );
            });
        });

    action
}

/// Moves the keyboard selection through the deepest column, and keeps the
/// preview pointed at it.
///
/// The column browser had no keyboard navigation at all - its list could only
/// be walked with the mouse, so in Column + Preview there was no way to step
/// through a folder watching each file's preview, which every other preview
/// layout allows. Up/Down/Home/End move through the deepest column's visible
/// items; a file lands in `selected_file` (and is queued for preview), a
/// folder is only highlighted, since a folder has nothing to show in the
/// preview pane.
///
/// `Enter` opens what the keyboard is on - a folder as a new column, a file
/// in its default program - matching what a click and a double-click do.
///
/// Returns an action when `Enter` opened a file; a folder is handled in place.
fn handle_columns_keyboard(
    ctx: &egui::Context,
    columns_state: &mut ColumnsViewState,
    show_hidden_files_folders: bool,
    preview_service: &mut Option<&mut PreviewService>,
) -> (Option<ItemViewerAction>, bool) {
    let (down, up, home, end, enter) = ctx.input(|i| {
        (
            i.key_pressed(egui::Key::ArrowDown),
            i.key_pressed(egui::Key::ArrowUp),
            i.key_pressed(egui::Key::Home),
            i.key_pressed(egui::Key::End),
            i.key_pressed(egui::Key::Enter),
        )
    });
    if !(down || up || home || end || enter) {
        return (None, false);
    }

    let Some(column) = columns_state.columns.last() else {
        return (None, false);
    };
    let visible: Vec<ColumnItem> = column
        .items
        .iter()
        .filter(|item| show_hidden_files_folders || !item.is_hidden)
        .cloned()
        .collect();
    if visible.is_empty() {
        return (None, false);
    }

    // Whatever is on screen as selected is where the keyboard carries on
    // from: its own last position, or the file a click selected.
    let current = columns_state
        .keyboard_selection
        .as_ref()
        .or(columns_state.selected_file.as_ref())
        .and_then(|path| visible.iter().position(|item| &item.path == path));

    if enter {
        if let Some(index) = current {
            let item = &visible[index];
            if item.is_dir {
                columns_state.columns.push(load_column(&item.path));
                columns_state.selected_file = None;
                columns_state.keyboard_selection = None;
                return (Some(ItemViewerAction::Open(item.path.clone())), true);
            }
            return (
                Some(ItemViewerAction::OpenWithDefault(vec![item.path.clone()])),
                true,
            );
        }
        return (None, false);
    }

    let next = match (current, down, up, home, end) {
        (_, _, _, true, _) => 0,
        (_, _, _, _, true) => visible.len() - 1,
        (None, true, _, _, _) => 0,
        (None, _, true, _, _) => visible.len() - 1,
        (Some(index), true, _, _, _) => (index + 1).min(visible.len() - 1),
        (Some(index), _, true, _, _) => index.saturating_sub(1),
        _ => return (None, false),
    };

    let item = &visible[next];
    columns_state.keyboard_selection = Some(item.path.clone());
    if item.is_dir {
        // A folder has nothing to preview - leaving the last file up while
        // the highlight is elsewhere would be the stale-preview bug the
        // other layouts just had fixed.
        columns_state.selected_file = None;
    } else {
        columns_state.selected_file = Some(item.path.clone());
        if let Some(service) = preview_service.as_deref_mut() {
            service.request(&item.path);
        }
    }
    (None, true)
}

/// Shared column-browser rendering. `current_dir` is the tab's actual navigated
/// directory (the last column); if it doesn't match what's cached, the column
/// list is rebuilt starting fresh from `current_dir` (e.g. the display mode was
/// just switched to a column layout, or the user navigated via the address bar).
/// When `preview_service` is `Some`, selecting a file also queues it for preview.
#[allow(clippy::too_many_arguments)]
fn draw_columns_core(
    ui: &mut egui::Ui,
    i18n: &I18n,
    columns_state: &mut ColumnsViewState,
    current_dir: &Path,
    show_hidden_files_folders: bool,
    icon_cache: &IconCache,
    palette: &ThemePalette,
    mut preview_service: Option<&mut PreviewService>,
    is_focused: bool,
    explorer_state: &mut ExplorerState,
    tags_state: &mut TagsState,
    settings_window: &mut SettingsWindow,
    hwnd: Option<HWND>,
    paste_enabled: bool,
    clipboard_set: &HashSet<PathBuf>,
    is_cut_mode: bool,
    rename_state: &mut Option<RenameState>,
) -> Option<ItemViewerAction> {
    // Keep every column up to (and including) whichever one already represents
    // `current_dir`, so clicking deeper into the tree never hides the columns
    // that led there. Only reset from scratch if `current_dir` isn't part of the
    // current chain at all.
    match columns_state
        .columns
        .iter()
        .position(|column| column.path == current_dir)
    {
        Some(idx) => columns_state.columns.truncate(idx + 1),
        None => columns_state.columns = vec![load_column(current_dir)],
    }

    // A navigation/refresh happened since these columns were last read from
    // disk (see `TabView::columns_view_state.needs_reload`'s doc comment) -
    // re-read every still-open column's contents so newly created, renamed,
    // or deleted files (from this app or externally) actually show up.
    if columns_state.needs_reload {
        for column in &mut columns_state.columns {
            column.loading = Some(read_column(&column.path));
        }
        columns_state.needs_reload = false;
    }

    // Pick up whatever the background reads have finished.
    for column in &mut columns_state.columns {
        let Some(load) = &column.loading else { continue };
        match load.rx.try_recv() {
            Ok(items) => {
                column.unreadable = items.is_none();
                column.items = items.unwrap_or_default();
                column.loading = None;
            }
            Err(crossbeam_channel::TryRecvError::Disconnected) => column.loading = None,
            Err(crossbeam_channel::TryRecvError::Empty) => {}
        }
    }

    let modal_input_blocked = tags_state.picker.is_some()
        || ui.ctx().memory(|mem| {
            mem.data
                .get_temp::<bool>(egui::Id::new(BLOCKING_MODAL_MEMORY_ID))
                .unwrap_or(false)
        });
    let double_click_navigates_up =
        !modal_input_blocked && settings_window.current_settings.double_click_navigates_up;

    let mut action = None;
    let keyboard_moved = if is_focused && !modal_input_blocked && rename_state.is_none() {
        let (keyboard_action, moved) = handle_columns_keyboard(
            ui.ctx(),
            columns_state,
            show_hidden_files_folders,
            &mut preview_service,
        );
        if keyboard_action.is_some() {
            action = keyboard_action;
        }
        moved
    } else {
        false
    };
    let mut navigate_up = false;
    let mut clicked_folder: Option<(usize, PathBuf)> = None;
    let mut selected_file: Option<PathBuf> = None;
    let mut opened_file: Option<PathBuf> = None;
    let mut context_menu_action: Option<ItemViewerAction> = None;

    let name_font_id = egui::FontId::proportional(palette.text_size);

    egui::ScrollArea::horizontal()
        .id_salt("columns_view_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                // Left padding to match every other layout's file/folder list,
                // which otherwise sits flush against the pane's edge.
                ui.add_space(8.0);

                let column_count = columns_state.columns.len();

                for (col_idx, column) in columns_state.columns.iter().enumerate() {
                    let column_width =
                        compute_column_width(ui, column, show_hidden_files_folders, &name_font_id);

                    // Sensed *before* the column's own rows are laid out into
                    // this same space: egui gives an overlapping click to
                    // whichever sense was registered last, so the rows still
                    // win their own pixels and only a double-click on a
                    // column's empty space below them reaches this.
                    //
                    // The last column takes whatever width is left over too.
                    // Unlike every other layout, this one usually doesn't fill
                    // its pane - a single 180px column leaves most of the view
                    // as dead space to the right, which is the first place
                    // somebody reaches for when they want "the empty
                    // background", and sensing only each column's own width
                    // left that whole area inert.
                    let background_width = if col_idx + 1 == column_count {
                        ui.available_width().max(column_width)
                    } else {
                        column_width
                    };
                    let column_bg = ui.interact(
                        egui::Rect::from_min_size(
                            ui.cursor().min,
                            egui::vec2(background_width, ui.available_height()),
                        ),
                        ui.id().with(("columns_view_background", col_idx)),
                        egui::Sense::click(),
                    );
                    if double_click_navigates_up && column_bg.double_clicked() {
                        navigate_up = true;
                    }
                    // A folder with nothing in it is one narrow column, and
                    // its own menu (below) covers only that column. The wide
                    // space beside it is where a right-click actually lands.
                    if col_idx + 1 == column_count && column.items.is_empty() && column.loading.is_none() {
                        draw_empty_folder_context_menu(
                            i18n,
                            palette,
                            &column_bg,
                            &column.path,
                            paste_enabled,
                            settings_window,
                            explorer_state,
                            hwnd,
                            &mut context_menu_action,
                        );
                    }

                    ui.allocate_ui_with_layout(
                        egui::vec2(column_width, ui.available_height()),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt(("columns_view_column", col_idx))
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    let selected_next_path = columns_state
                                        .columns
                                        .get(col_idx + 1)
                                        .map(|next| next.path.clone());
                                    let is_last_column = col_idx + 1 == column_count;

                                    for item in &column.items {
                                        if item.is_hidden && !show_hidden_files_folders {
                                            continue;
                                        }

                                        let keyboard_on_this = is_last_column
                                            && columns_state.keyboard_selection.as_ref()
                                                == Some(&item.path);
                                        let is_selected = keyboard_on_this
                                            || if item.is_dir {
                                                selected_next_path.as_ref() == Some(&item.path)
                                            } else {
                                                is_last_column
                                                    && columns_state.selected_file.as_ref()
                                                        == Some(&item.path)
                                            };

                                        let (rect, resp) = ui.allocate_exact_size(
                                            egui::vec2(ui.available_width(), ROW_HEIGHT),
                                            egui::Sense::click(),
                                        );

                                        // A keypress has no row response of
                                        // its own to scroll with, so the row
                                        // it moved to has to pull itself in.
                                        if keyboard_moved && keyboard_on_this {
                                            resp.scroll_to_me(Some(egui::Align::Center));
                                        }

                                        // Set right after creating a new
                                        // file/folder so the user can
                                        // immediately see and rename it -
                                        // this view's own selection concept
                                        // (`selected_next_path`/`columns_
                                        // state.selected_file`) doesn't
                                        // apply cleanly to a just-created,
                                        // not-yet-drilled-into folder, so
                                        // this only scrolls it into view
                                        // and leaves the rename box (driven
                                        // by `rename_state` regardless of
                                        // selection) to provide the actual
                                        // focus.
                                        if explorer_state
                                            .pending_selection_paths
                                            .as_deref()
                                            == Some(std::slice::from_ref(&item.path))
                                        {
                                            if !explorer_state.pending_selection_quiet {
                                                resp.scroll_to_me(Some(egui::Align::Center));
                                            }
                                            explorer_state.pending_selection_paths = None;
                                        }

                                        if is_selected || resp.hovered() {
                                            ui.painter().rect_filled(
                                                rect,
                                                egui::CornerRadius::same(palette.small_radius),
                                                if is_selected {
                                                    palette.primary_active
                                                } else {
                                                    palette.primary_hover
                                                },
                                            );
                                        }

                                        const ICON_SIZE: f32 = 16.0;
                                        let icon_area = egui::Rect::from_min_size(
                                            rect.left_center() - egui::vec2(0.0, ICON_SIZE * 0.5),
                                            egui::vec2(ICON_SIZE, ICON_SIZE),
                                        );
                                        let text_x = if let Some(glyph) = icon_cache
                                            .get_custom_folder_icon(&item.path, item.is_dir)
                                        {
                                            ui.painter().text(
                                                icon_area.center(),
                                                egui::Align2::CENTER_CENTER,
                                                glyph,
                                                egui::FontId::proportional(ICON_SIZE),
                                                palette.icon_colored_hover,
                                            );
                                            icon_area.right() + 6.0
                                        } else if let Some(texture) =
                                            icon_cache.get(&item.path, item.is_dir)
                                        {
                                            ui.painter().image(
                                                (&texture).into(),
                                                icon_area,
                                                egui::Rect::from_min_size(
                                                    egui::pos2(0.0, 0.0),
                                                    egui::vec2(1.0, 1.0),
                                                ),
                                                palette.icon_colored_hover,
                                            );
                                            icon_area.right() + 6.0
                                        } else {
                                            rect.left() + 6.0
                                        };

                                        let is_renaming = rename_state
                                            .as_ref()
                                            .map(|rs| rs.path == item.path)
                                            .unwrap_or(false);

                                        if is_renaming {
                                            let stub_file = column_item_to_file_item(item);
                                            let text_rect = egui::Rect::from_min_max(
                                                egui::pos2(text_x, rect.top()),
                                                rect.right_bottom(),
                                            );

                                            if let Some(rename_action) = handle_editing_file_name(
                                                ui,
                                                i18n,
                                                &stub_file,
                                                is_selected,
                                                palette,
                                                text_rect,
                                                &mut *rename_state,
                                            ) {
                                                context_menu_action = Some(rename_action);
                                            }

                                            continue;
                                        }

                                        // Reserve room for the drill-in caret on folders so
                                        // long names truncate before reaching it, instead of
                                        // overflowing past the column into whatever's next
                                        // (the next column, or the preview pane).
                                        let caret_reserved = if item.is_dir { 16.0 } else { 4.0 };
                                        let max_text_width =
                                            (rect.right() - text_x - caret_reserved).max(0.0);
                                        let name_font_id =
                                            egui::FontId::proportional(palette.text_size);
                                        let text_color = ui.visuals().text_color();
                                        let (display_name, _) = truncate_item_text(
                                            ui,
                                            &item.name,
                                            max_text_width,
                                            &name_font_id,
                                            text_color,
                                        );

                                        ui.painter().text(
                                            egui::pos2(text_x, rect.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            display_name,
                                            name_font_id,
                                            text_color,
                                        );

                                        if item.is_dir {
                                            ui.painter().text(
                                                rect.right_center() - egui::vec2(6.0, 0.0),
                                                egui::Align2::RIGHT_CENTER,
                                                regular::CARET_RIGHT,
                                                egui::FontId::proportional(palette.text_size),
                                                ui.visuals().weak_text_color(),
                                            );
                                        }

                                        if resp.hovered() {
                                            ui.ctx()
                                                .set_cursor_icon(egui::CursorIcon::PointingHand);
                                        }

                                        if item.is_dir {
                                            // Folders drill in on a single click - that's
                                            // the whole point of a column browser.
                                            if resp.clicked() {
                                                clicked_folder = Some((col_idx, item.path.clone()));
                                            }
                                            if resp.middle_clicked()
                                                && settings_window
                                                    .current_settings
                                                    .middle_click_opens_new_tab
                                            {
                                                context_menu_action =
                                                    Some(ItemViewerAction::OpenInNewTab(
                                                        item.path.clone(),
                                                    ));
                                            }
                                        } else {
                                            // Files: single click selects (and previews,
                                            // if a preview pane is present); double-click
                                            // opens, matching every other view in the app.
                                            if resp.clicked() {
                                                selected_file = Some(item.path.clone());
                                                columns_state.keyboard_selection =
                                                    Some(item.path.clone());
                                            }
                                            if resp.double_clicked() {
                                                opened_file = Some(item.path.clone());
                                            }
                                        }

                                        if resp.secondary_clicked() && !item.is_dir {
                                            selected_file = Some(item.path.clone());
                                        }

                                        let stub_file = column_item_to_file_item(item);
                                        let item_is_cut =
                                            is_cut_mode && clipboard_set.contains(&item.path);

                                        Popup::context_menu(&resp)
                                            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                                            .show(|ui| {
                                                handle_context_menu_actions(
                                                    ui,
                                                    i18n,
                                                    &stub_file,
                                                    is_selected,
                                                    paste_enabled,
                                                    false,
                                                    false,
                                                    item_is_cut,
                                                    &mut context_menu_action,
                                                    palette,
                                                    &mut *explorer_state,
                                                    &mut *tags_state,
                                                    &mut *settings_window,
                                                    hwnd,
                                                    icon_cache,
                                                    false,
                                                    &mut column.items.iter().map(|i| (i.path.as_path(), i.is_dir)),
                                                );
                                            });
                                    }

                                    if let Some(load) = column.loading.as_ref().filter(|_| column.items.is_empty()) {
                                        let waited = load.started.elapsed();
                                        if waited >= LOADING_WORTH_SAYING {
                                            ui.add_space(8.0);
                                            ui.horizontal(|ui| {
                                                ui.add(egui::Spinner::new().size(14.0));
                                                ui.weak(i18n.tr("status_loading"));
                                            });
                                        } else {
                                            ui.ctx().request_repaint_after(LOADING_WORTH_SAYING - waited);
                                        }
                                    } else if column.items.is_empty() {
                                        ui.add_space(8.0);
                                        ui.weak(i18n.tr(if column.unreadable {
                                            "folder_cannot_open"
                                        } else {
                                            "folder_is_empty"
                                        }));

                                        // This column has no items to
                                        // right-click, and (unlike every
                                        // other view) the column browser
                                        // never had a background right-click
                                        // menu at all, even for a non-empty
                                        // column - only per-item ones. Give
                                        // an empty column the same New
                                        // Folder/New File/Open Terminal/
                                        // Properties/Windows-menu affordance
                                        // every other empty-folder view now
                                        // has, scoped to *this* column's own
                                        // directory.
                                        let empty_rect = ui.available_rect_before_wrap();
                                        let empty_resp = ui.interact(
                                            empty_rect,
                                            ui.id().with(("empty_column_bg", col_idx)),
                                            egui::Sense::click(),
                                        );
                                        draw_empty_folder_context_menu(
                                            i18n,
                                            palette,
                                            &empty_resp,
                                            &column.path,
                                            paste_enabled,
                                            settings_window,
                                            explorer_state,
                                            hwnd,
                                            &mut context_menu_action,
                                        );

                                        // This covers the rest of an empty
                                        // column, and is registered after
                                        // the column background above - so
                                        // it, not that one, is what a
                                        // double-click here actually hits.
                                        if double_click_navigates_up
                                            && empty_resp.double_clicked()
                                        {
                                            navigate_up = true;
                                        }
                                    }

                                    // Bottom padding so the last item isn't
                                    // flush against the pane border.
                                    ui.add_space(12.0);
                                });
                        },
                    );

                    if col_idx + 1 < column_count {
                        ui.separator();
                    }
                }
            });
        });

    if let Some((col_idx, path)) = clicked_folder {
        columns_state.columns.truncate(col_idx + 1);
        columns_state.columns.push(load_column(&path));
        columns_state.selected_file = None;
        action = Some(ItemViewerAction::Open(path));
    } else if let Some(path) = opened_file {
        action = Some(ItemViewerAction::OpenWithDefault(vec![path]));
    } else if let Some(path) = selected_file {
        if let Some(service) = preview_service.as_deref_mut() {
            service.request(&path);
        }
        columns_state.selected_file = Some(path);
    }

    if context_menu_action.is_some() {
        action = context_menu_action;
    }

    // Last: a double-click on empty space can't also have been a click on an
    // item, so there is nothing above it worth preserving.
    if navigate_up {
        action = Some(ItemViewerAction::NavigateUp);
    }

    action
}

/// Builds a minimal `FileItem` stub from a `ColumnItem` for reuse with the
/// shared context-menu handler, which only reads `path`/`is_dir` from it -
/// the column browser doesn't track the extra metadata (size, dates) that a
/// full directory scan would provide.
fn column_item_to_file_item(item: &ColumnItem) -> FileItem {
    FileItem::new(
        item.name.clone(),
        item.path.clone(),
        item.is_dir,
        item.is_hidden,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
    )
}

/// Sizes a column to fit the longest visible item name in it (icon and
/// drill-in caret included), clamped to a sane range so one huge file name
/// can't blow the column out and an empty/all-short folder doesn't shrink it
/// to nothing.
fn compute_column_width(
    ui: &egui::Ui,
    column: &ColumnEntry,
    show_hidden_files_folders: bool,
    font_id: &egui::FontId,
) -> f32 {
    const ICON_AND_PADDING: f32 = 16.0 + 6.0 + 6.0;
    const CARET_RESERVED: f32 = 16.0;

    let max_name_width = column
        .items
        .iter()
        .filter(|item| show_hidden_files_folders || !item.is_hidden)
        .map(|item| {
            ui.painter()
                .layout_no_wrap(
                    item.name.clone(),
                    font_id.clone(),
                    ui.visuals().text_color(),
                )
                .size()
                .x
        })
        .fold(0.0_f32, f32::max);

    (max_name_width + ICON_AND_PADDING + CARET_RESERVED).clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH)
}

/// A new, still-empty column for `path`, with its contents being read in the
/// background.
fn load_column(path: &Path) -> ColumnEntry {
    ColumnEntry {
        path: path.to_path_buf(),
        items: Vec::new(),
        loading: Some(read_column(path)),
        unreadable: false,
    }
}

/// Reads a folder for the column browser on its own thread and hands the
/// sorted items back. Reading here in the draw code froze the window for as
/// long as the folder took to answer - seconds on a share or a disk that had
/// spun down - every time a column was opened or refreshed.
fn read_column(path: &Path) -> ColumnLoad {
    let (tx, rx) = crossbeam_channel::bounded(1);
    let path = path.to_path_buf();
    std::thread::spawn(move || {
        if tx.send(read_column_items(&path)).is_ok() {
            crate::gui::windows::windowsoverrides::request_repaint();
        }
    });
    ColumnLoad {
        rx,
        started: std::time::Instant::now(),
    }
}

/// `None` when the folder could not be opened at all.
fn read_column_items(path: &Path) -> Option<Vec<ColumnItem>> {
    let mut items = Vec::new();

    for entry in std::fs::read_dir(path).ok()?.flatten() {
        let Ok(metadata) = entry.metadata() else {
            continue;
        };

        let name = entry.file_name().to_string_lossy().to_string();
        let is_hidden = metadata
            .file_attributes()
            & 0x2 // FILE_ATTRIBUTE_HIDDEN
            != 0;

        items.push(ColumnItem {
            name,
            path: entry.path(),
            is_dir: metadata.is_dir(),
            is_hidden,
        });
    }

    // Folders first, then case-insensitive name. `sort_by_cached_key`
    // lowercases each name once, instead of twice per comparison.
    items.sort_by_cached_key(|item| (!item.is_dir, item.name.to_ascii_lowercase()));
    Some(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_column_opens_empty_and_its_contents_arrive_sorted_folders_first() {
        let dir = std::env::temp_dir().join(format!("eden_columns_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("zeta")).unwrap();
        std::fs::create_dir_all(dir.join("Alpha")).unwrap();
        std::fs::write(dir.join("b.txt"), b"b").unwrap();
        std::fs::write(dir.join("A.txt"), b"a").unwrap();

        // Nothing is read on the calling thread: the column starts empty.
        let column = load_column(&dir);
        assert!(column.items.is_empty());
        let items = column
            .loading
            .expect("a new column is loading")
            .rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the read finishes")
            .expect("the folder opens");
        let names: Vec<&str> = items.iter().map(|item| item.name.as_str()).collect();
        assert_eq!(names, ["Alpha", "zeta", "A.txt", "b.txt"]);
        assert!(items[0].is_dir && !items[2].is_dir);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_that_cannot_be_opened_is_told_apart_from_an_empty_one() {
        let missing = std::env::temp_dir().join(format!("eden_columns_missing_{}", std::process::id()));
        let read = |path: &Path| {
            load_column(path)
                .loading
                .unwrap()
                .rx
                .recv_timeout(std::time::Duration::from_secs(10))
                .expect("the read finishes")
        };
        assert!(read(&missing).is_none());

        std::fs::create_dir_all(&missing).unwrap();
        assert_eq!(read(&missing).map(|items| items.len()), Some(0));
        let _ = std::fs::remove_dir_all(&missing);
    }
}
