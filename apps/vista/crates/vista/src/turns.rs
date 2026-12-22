//! Work done one piece for each turn of the main loop, so that the window draws and answers
//! between pieces. Idle callbacks added one by one would all run in the same turn.

use std::cell::Cell;
use std::rc::Rc;

use ndl::gtk::glib;
use nodalia_gtk as ndl;

#[derive(Default)]
pub struct Turns(Rc<Cell<bool>>);

impl Turns {
    /// Calls `step` once for each turn until it says there is nothing left to do. Asking again
    /// while that is going on does nothing: the running work finds what was added.
    pub fn run(&self, mut step: impl FnMut() -> bool + 'static) {
        if self.0.replace(true) {
            return;
        }
        let running = self.0.clone();
        glib::idle_add_local(move || {
            if step() {
                glib::ControlFlow::Continue
            } else {
                running.set(false);
                glib::ControlFlow::Break
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn does_one_piece_a_turn_and_runs_once_at_a_time() {
        let context = glib::MainContext::default();
        let _guard = context.acquire().expect("the main context");
        let turns = Turns::default();
        let done = Rc::new(Cell::new(0));
        let count = done.clone();
        turns.run(move || {
            count.set(count.get() + 1);
            count.get() < 3
        });
        turns.run(|| panic!("already running"));
        context.iteration(false);
        assert_eq!(done.get(), 1);
        while context.iteration(false) {}
        assert_eq!(done.get(), 3);
        // Finished work can be asked for again.
        let count = done.clone();
        turns.run(move || {
            count.set(10);
            false
        });
        while context.iteration(false) {}
        assert_eq!(done.get(), 10);
    }
}
