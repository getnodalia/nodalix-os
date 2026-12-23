//! The lists Reminders shows and the quick way to add to them.

use glib::TimeZone;
use nodalix_pim::date::Date;
pub use nodalix_pim::quick::quick;
use nodalix_pim::task::{Draft, Task};

/// What the window is showing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum View {
    /// Due today or before.
    Today,
    /// With a date.
    Scheduled,
    All,
    Flagged,
    Completed,
    /// One list, by its identifier.
    List(String),
}

impl View {
    /// Whether the task belongs here. A list can show its done tasks too.
    pub fn holds(&self, task: &Task, today: Date, local: &TimeZone, show_done: bool) -> bool {
        let done = task.done();
        match self {
            Self::Completed => done,
            Self::List(uid) => task.list == *uid && (show_done || !done),
            _ if done => false,
            Self::Today => task.due(local).is_some_and(|(d, _)| d <= today),
            Self::Scheduled => task.due(local).is_some(),
            Self::All => true,
            Self::Flagged => task.flagged(),
        }
    }

    /// The number on its card.
    pub fn count(&self, tasks: &[Task], today: Date, local: &TimeZone) -> usize {
        tasks
            .iter()
            .filter(|t| self.holds(t, today, local, false))
            .count()
    }

    /// What a task added while looking at this starts out with.
    pub fn draft(&self, mut draft: Draft, today: Date) -> Draft {
        match self {
            Self::Today | Self::Scheduled if draft.due.is_none() => draft.due = Some(today),
            Self::Flagged => draft.flagged = true,
            _ => {}
        }
        draft
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodalix_pim::task::read;

    fn today() -> Date {
        // A Monday.
        Date::new(2027, 1, 4).unwrap()
    }

    #[test]
    fn the_smart_lists() {
        let tasks = read(
            "l",
            &[
                "BEGIN:VTODO\nUID:1\nDUE;VALUE=DATE:20270101\nEND:VTODO".into(),
                "BEGIN:VTODO\nUID:2\nDUE;VALUE=DATE:20270110\nPRIORITY:1\nEND:VTODO".into(),
                "BEGIN:VTODO\nUID:3\nSTATUS:COMPLETED\nEND:VTODO".into(),
                "BEGIN:VTODO\nUID:4\nEND:VTODO".into(),
            ],
        );
        let utc = TimeZone::utc();
        let count = |view: View| view.count(&tasks, today(), &utc);
        assert_eq!(count(View::Today), 1);
        assert_eq!(count(View::Scheduled), 2);
        assert_eq!(count(View::All), 3);
        assert_eq!(count(View::Flagged), 1);
        assert_eq!(count(View::Completed), 1);
        assert_eq!(count(View::List("l".into())), 3);
        assert_eq!(count(View::List("other".into())), 0);
        assert!(View::List("l".into()).holds(&tasks[2], today(), &utc, true));
    }

    #[test]
    fn a_view_gives_new_tasks_its_traits() {
        assert_eq!(
            View::Today.draft(Draft::default(), today()).due,
            Some(today())
        );
        assert!(View::Flagged.draft(Draft::default(), today()).flagged);
        assert_eq!(View::All.draft(Draft::default(), today()), Draft::default());
    }
}
