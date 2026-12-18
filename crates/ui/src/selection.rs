//! The table's selection grammar: which verbs the kit owns and which the app
//! builds over them.
//!
//! Three facts, three owners of the truth, as the old crate kept them: the set
//! says what is selected, the anchor says where a range grows from, and the
//! focus says where the keyboard is. Running, selected and focused stay
//! independent reads.
//!
//! # Who does which verb
//!
//! The kit, under `TableState::multi_select(true)` (`containers/table.rs`:
//! `TableState::click` and `handle_key`, decoded by `list_nav::NavPolicy`):
//!
//! - A plain click replaces the set with its row and moves the anchor to it.
//! - A Ctrl click (Cmd on macOS) toggles its row, leaves the rest alone, and
//!   moves the anchor and the focus to it.
//! - A Shift click replaces the set with the range from the anchor, and the
//!   anchor stays.
//! - Arrow Up and Down move the focus and make its row the set.
//! - Shift+Arrow extends the range from the anchor to the new focus.
//! - Ctrl-A selects every row the table shows.
//! - Enter on a row opens it.
//!
//! The app:
//!
//! - A header press or a press below the last row clears the set. The kit
//!   gives those two surfaces no handler: a header cell only sorts, and the
//!   blank viewport is inert. [`App::clear_on_chrome_press`] hears every
//!   press and clears the ones that land on the table's header or below its
//!   last row.
//! - Escape clears the whole set. The kit's own Escape keeps the focused row
//!   when two or more are selected and ignores the key when one is; the old
//!   model cleared all. [`on_table_key_preview`] runs in the capture phase,
//!   before the kit, so the kit never sees that Escape. While a dialog is
//!   open the modal stops the preview, so the dialog keeps Escape, as T44
//!   asks.
//! - Deleting a selected row clears the set whole, as a reload does when a
//!   selected row is gone: the kit keeps the set and the anchor together and
//!   offers no writer for a multi-row set, so the app cannot prune one row
//!   out of it.
//! - The batch snapshot: [`crate::batch`] reads the set once at invocation.
//!
//! The focus is the kit's `cursor()`, which the app reads through
//! [`App::focus`].

use manyproxy_core::ProxyConfig;
use rune::{KeyEvent, Mods, PointerButton, PointerEvent, Tx};

use crate::{batch::BatchRun, domain_id, row_key, table_style, App};

impl App {
    /// The selected ids in the order the table shows them. The kit keys rows
    /// by element key (`row-{id}`), so each id is asked for by its key.
    pub fn selected_ids(&self) -> Vec<String> {
        self.sorted
            .iter()
            .filter(|id| self.table.is_selected(row_key(id).as_str()))
            .cloned()
            .collect()
    }

    /// The row the keyboard is on: the kit's cursor, as a domain id.
    pub fn focus(&self) -> Option<String> {
        self.table.cursor().map(domain_id).map(str::to_owned)
    }

    /// The one selected row, when exactly one is selected.
    pub fn single_selected(&self) -> Option<&ProxyConfig> {
        let mut ids = self.selected_ids();
        match (ids.pop(), ids.is_empty()) {
            (Some(id), true) => self.row(&id),
            _ => None,
        }
    }

    /// The kit moved the cursor to another row, by click or by key, and has
    /// already changed the set; the app only notes that the set changed.
    pub fn cursor_moved(&mut self) {
        self.selection_changed();
        self.notice = None;
    }

    /// Clears the set, the anchor and the focus, keeping the sort: a scope
    /// change and a delete of a selected row both need all three gone, and the
    /// kit offers no writer for the anchor or the cursor.
    pub fn reset_table_selection(&mut self) {
        let sort = self
            .table
            .sort()
            .map(|(column, direction)| (column.to_owned(), direction));
        self.table = rune_kit::TableState::new().multi_select(true);
        if let Some((column, direction)) = sort {
            self.table.set_sort(column, direction);
        }
        self.selection_changed();
        self.sync();
    }

    /// Runs after every change to the set: a finished batch's result belongs
    /// to the rows it snapshotted, not to whatever is selected now. A batch
    /// still in flight keeps reporting, so a mid-flight click cannot hide the
    /// outcome it is about to land.
    pub fn selection_changed(&mut self) {
        if self.batch.as_ref().is_some_and(BatchRun::is_finished) {
            self.batch = None;
        }
    }

    /// Every press anywhere in the window, ahead of the pressed element's own
    /// handler: a press on the table's header or below its last row clears
    /// the set. A press on a row is the kit's to interpret (it may toggle or
    /// extend), and a press outside the table is nobody's here, so both are
    /// left alone. The kit clears nothing on either surface.
    ///
    /// The rows fill their band top-down and overflow it only by scrolling,
    /// so a press below the band is below the last row whenever the band ends
    /// inside the table.
    pub fn clear_on_chrome_press(&mut self, press: &PointerEvent, button: PointerButton) {
        // A press the toast region claimed is the toast's, not the table's:
        // the region is painted above and its observer ran first.
        let on_toast = std::mem::take(&mut self.press_on_toast);
        if button != PointerButton::Primary || on_toast {
            return;
        }
        let inside = press.x >= 0.0 && press.x <= press.w && press.y >= 0.0 && press.y <= press.h;
        // The table's own pitch and header height at the user's text size,
        // so this agrees with where the kit drew the rows whatever the
        // density and the text size.
        let style = table_style(
            self.density,
            crate::scaled_kit(true, self.settings.text_size),
        );
        let rows_end = style.header_height + self.visible.len() as f32 * style.row_height;
        if inside && (press.y < style.header_height || press.y > rows_end) {
            self.table.clear_selection();
            self.selection_changed();
        }
    }
}

/// The capture phase, ahead of the kit's own key handling: Escape clears the
/// whole set while there is one, and Ctrl-A is a change to the set that the
/// kit reports through no callback. Returns whether the kit must not see the
/// key. With nothing selected and no dialog open, Escape falls through.
pub fn on_table_key_preview(app: &mut App, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    if ev.key == rune::Key::Escape && ev.mods == Mods::default() && app.table.selected_len() > 0 {
        app.table.clear_selection();
        app.selection_changed();
        return true;
    }
    if ev.is_command('a') {
        app.selection_changed();
    }
    false
}
