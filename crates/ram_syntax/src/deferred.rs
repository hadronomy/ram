//! Values that free their memory on a background thread.

use std::ops::Deref;
use std::sync::LazyLock;
use std::sync::mpsc::{self, Sender};
use std::{fmt, thread};

/// A value whose drop runs on the `ram-drop` thread instead of the thread
/// that lets go of it.
///
/// Use it for a value that is slow to free and that is often freed where
/// someone waits. The drop itself costs one allocation and a channel send.
pub(crate) struct Deferred<T: Send + 'static>(Option<T>);

type Garbage = Box<dyn Send>;

/// The one thread that frees deferred values, started by the first drop.
/// `None` if the thread did not start: then values drop where they are.
static DROPPER: LazyLock<Option<Sender<Garbage>>> = LazyLock::new(|| {
    let (sender, garbage) = mpsc::channel::<Garbage>();
    thread::Builder::new()
        .name("ram-drop".to_owned())
        .spawn(move || garbage.into_iter().for_each(drop))
        .ok()?;
    Some(sender)
});

impl<T: Send + 'static> Deferred<T> {
    pub(crate) fn new(value: T) -> Self {
        Self(Some(value))
    }
}

impl<T: Send + 'static> Deref for Deferred<T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.0.as_ref().expect("only `drop` takes the value")
    }
}

impl<T: Send + 'static> Drop for Deferred<T> {
    fn drop(&mut self) {
        let Some(value) = self.0.take() else { return };
        if let Some(dropper) = &*DROPPER {
            // The receiver lives as long as the process, so this cannot fail.
            // If it did, the value would come back in the error and drop here.
            let _ = dropper.send(Box::new(value));
        }
    }
}

impl<T: Send + Clone + 'static> Clone for Deferred<T> {
    fn clone(&self) -> Self {
        Self::new(T::clone(self))
    }
}

impl<T: Send + fmt::Debug + 'static> fmt::Debug for Deferred<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        T::fmt(self, f)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{self, Sender};
    use std::thread;
    use std::time::Duration;

    use super::Deferred;

    /// Says on which thread it drops.
    struct Probe(Sender<Option<String>>);

    impl Drop for Probe {
        fn drop(&mut self) {
            let _ = self.0.send(thread::current().name().map(str::to_owned));
        }
    }

    #[test]
    fn a_deferred_value_drops_on_the_drop_thread() {
        let (sender, dropped_on) = mpsc::channel();
        drop(Deferred::new(Probe(sender)));
        let thread = dropped_on.recv_timeout(Duration::from_secs(5)).expect("the probe dropped");
        assert_eq!(thread.as_deref(), Some("ram-drop"));
    }
}
