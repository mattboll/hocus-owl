//! Motion in the window (opening.md, section 6): the desktop's reduced
//! motion followed, frames asked for only while something moves, and what
//! moves at the window's own level: a sheet as it comes, the toast. The
//! list and the outbox's bars move by themselves, told the motion here.

use iced::Task;

use super::{Message, Window};
use crate::sending;
use crate::sidebar;
use crate::triage::Toast;
use crate::ui::motion::{self, Motion, Pace, Pose};

impl Window {
    /// The clock motion runs on: a test's, moved by hand.
    pub fn set_pace(&mut self, pace: Pace) {
        self.pace = pace;
        self.share_motion();
    }

    /// The desktop's reduced motion: nothing moves, spinners and
    /// countdowns are still.
    pub fn still(&self) -> bool {
        self.reduced == Some(true)
    }

    /// Whether the window asks for frames: something moves. Never at rest,
    /// never with reduced motion.
    pub fn moving(&self) -> bool {
        if self.still() {
            return false;
        }
        let now = self.pace.now();
        self.list.moving()
            || self.sending.moving()
            // Its countdown shrinks.
            || self.triage.toast.is_some()
            || self.sheet_rise.as_ref().is_some_and(|rise| rise.moving(now))
            || (!self.narrow() && self.sidebar.spinning(&self.side_context(self.look())))
    }

    /// What the parts that move keep.
    fn motion(&self) -> Motion {
        Motion {
            pace: self.pace.clone(),
            moves: self.reduced == Some(false),
            still: self.still(),
        }
    }

    /// The desktop said whether things move: every part follows, what
    /// moves ended at once when they no longer do.
    pub(super) fn set_reduced(&mut self, reduced: bool) {
        self.reduced = Some(reduced);
        self.share_motion();
    }

    fn share_motion(&mut self) {
        let motion = self.motion();
        if !motion.moves {
            self.sheet_rise = None;
            if let Some(toast) = &mut self.triage.toast {
                toast.still();
            }
        }
        self.list.set_motion(motion.clone());
        self.sending.set_motion(motion);
    }

    /// A frame: each part moves on to now, and drops what is done.
    pub(super) fn frame(&mut self) -> Task<Message> {
        let now = self.pace.now();
        self.list.frame();
        if let Some(toast) = &mut self.triage.toast
            && !toast.tick(now)
        {
            self.triage.toast = None;
        }
        if self
            .sheet_rise
            .as_ref()
            .is_some_and(|rise| !rise.moving(now))
        {
            self.sheet_rise = None;
        }
        let sent = self.on_sending(sending::Msg::Tick(now));
        let spun = self.on_sidebar(sidebar::Message::Frame(now));
        Task::batch([sent, spun])
    }

    /// After each message: a toast just made shows from now, rising as it
    /// comes; a sheet just shown comes.
    pub(super) fn follow_foot(&mut self) {
        if self.triage.toast.as_ref().is_some_and(Toast::new_one) {
            let now = self.pace.now();
            let rise = self.motion().start(motion::RISE);
            self.triage.toast = self.triage.toast.take().map(|t| t.shown(now, rise));
        }
        let shown = self.sheets.is_open()
            || self.triage.trash.is_some()
            || self.reader.has_sheet()
            || self.composing.conflicted();
        if shown && !self.sheet_shown {
            self.sheet_rise = self.motion().start(motion::SHEET);
        }
        if !shown {
            self.sheet_rise = None;
        }
        self.sheet_shown = shown;
    }

    /// Where a sheet is as it comes.
    pub(super) fn sheet_pose(&self) -> Pose {
        let now = self.pace.now();
        self.sheet_rise
            .as_ref()
            .map_or(Pose::REST, |rise| motion::sheet(rise.at(now)))
    }

    /// The toast, as it comes: where it is.
    pub(super) fn toast_pose(&self) -> Pose {
        let now = self.pace.now();
        self.triage
            .toast
            .as_ref()
            .map_or(Pose::REST, |toast| toast.pose(now))
    }
}
