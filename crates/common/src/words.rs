//! What a dictation has heard so far, for a client to show while it
//! records: its words as they would be typed, then, as it ends, the words
//! it came to. The session notes them only while a client listens, and
//! only the last of them is held, in memory, until the last client goes.
//! They leave through say's `/words` alone, and are never logged.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::sync::Notify;

/// The words noted last, shared by the session that notes them and the
/// clients that read them. Cheap to clone; every clone shares them.
/// Nothing is noted by default, as in tests and a part run alone.
#[derive(Clone, Default)]
pub struct Words(Arc<Shared>);

#[derive(Default)]
struct Shared {
    heard: Mutex<Heard>,
    /// The clients listening.
    listeners: AtomicUsize,
    /// Wakes the clients asleep in `stirred`.
    woken: Notify,
}

/// A dictation's words, as last noted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    /// How many times they have been noted changed, wrapping.
    pub n: u64,
    /// The words so far, or all of them once it has ended.
    pub text: String,
    /// The dictation has ended.
    pub ended: bool,
}

impl Words {
    /// Whether a client listens: with none, nothing is noted.
    pub fn listened(&self) -> bool {
        self.0.listeners.load(Relaxed) > 0
    }

    /// Notes `text`, what a dictation has heard so far, or all it heard
    /// once it has `ended`. Only a change counts, but an end always does,
    /// so each is told once. Nothing is kept while no client listens.
    pub fn heard(&self, text: &str, ended: bool) {
        let mut heard = self.lock();
        if !self.listened() || (!ended && !heard.ended && heard.text == text) {
            return;
        }
        heard.n = heard.n.wrapping_add(1);
        text.clone_into(&mut heard.text);
        heard.ended = ended;
        drop(heard);
        self.0.woken.notify_waiters();
    }

    /// The words, where they were noted since change `seen`; `None` while
    /// they were not.
    pub fn after(&self, seen: Option<u64>) -> Option<Heard> {
        let heard = self.lock();
        (seen != Some(heard.n)).then(|| heard.clone())
    }

    /// Sleeps until the words are noted changed since `seen`.
    pub async fn stirred(&self, seen: Option<u64>) {
        loop {
            let mut woken = std::pin::pin!(self.0.woken.notified());
            // Waiting before looking, so nothing noted meanwhile is missed.
            woken.as_mut().enable();
            if self.after(seen).is_some() {
                return;
            }
            woken.await;
        }
    }

    /// A client listening, until it is dropped.
    pub fn listen(&self) -> Listening {
        self.0.listeners.fetch_add(1, Relaxed);
        Listening(self.clone())
    }

    fn lock(&self) -> MutexGuard<'_, Heard> {
        self.0.heard.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A client listening to `Words`; dropped, it no longer is, and once the
/// last has gone the words are let go.
pub struct Listening(Words);

impl Drop for Listening {
    fn drop(&mut self) {
        let words = &self.0;
        if words.0.listeners.fetch_sub(1, Relaxed) == 1 {
            words.lock().text = String::new();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::pin::pin;
    use std::task::{Context, Wake, Waker};

    #[test]
    fn words_are_noted_only_for_a_client_and_let_go_with_the_last() {
        let words = Words::default();
        words.heard("We split", false);
        assert_eq!(words.after(None), Some(Heard::default()), "nobody listens");
        assert!(!words.listened());

        let (one, two) = (words.listen(), words.clone().listen());
        assert!(words.listened());
        words.heard("We split", false);
        let heard = words.after(None).unwrap();
        assert_eq!((heard.n, heard.text.as_str()), (1, "We split"));
        drop(one);
        assert_eq!(words.after(None).unwrap().text, "We split", "one listens");
        drop(two);
        assert!(!words.listened());
        assert_eq!(words.after(None).unwrap().text, "", "let go");
    }

    #[test]
    fn a_change_is_noted_and_an_end_always_is() {
        let words = Words::default();
        let _listening = words.listen();
        words.heard("We split", false);
        let first = words.after(None).unwrap().n;
        words.heard("We split", false);
        assert_eq!(words.after(Some(first)), None, "the same words");
        words.heard("We split the daemon", false);
        let heard = words.after(Some(first)).unwrap();
        assert_eq!(
            (heard.text.as_str(), heard.ended),
            ("We split the daemon", false)
        );

        words.heard("", true);
        let ended = words.after(Some(heard.n)).unwrap();
        assert_eq!((ended.text.as_str(), ended.ended), ("", true));
        words.heard("", true);
        let again = words.after(Some(ended.n)).expect("another end, told too");
        assert_eq!((again.text.as_str(), again.ended), ("", true));
        words.heard("", false);
        assert!(words.after(Some(again.n)).is_some(), "the next dictation");
    }

    /// Counts the wakes a sleeper is given.
    #[derive(Default)]
    struct Woken(AtomicUsize);

    impl Wake for Woken {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Relaxed);
        }
    }

    /// A client with nothing to send sleeps until the words change.
    #[test]
    fn a_sleeper_is_woken_as_the_words_change() {
        let words = Words::default();
        let _listening = words.listen();
        let woken = Arc::new(Woken::default());
        let waker = Waker::from(woken.clone());
        let cx = &mut Context::from_waker(&waker);
        let seen = words.after(None).map(|heard| heard.n);
        let mut sleeper = pin!(words.stirred(seen));
        assert!(sleeper.as_mut().poll(cx).is_pending());
        words.heard("We split", false);
        assert_eq!(woken.0.load(Relaxed), 1);
        assert!(sleeper.as_mut().poll(cx).is_ready());
        // What came before it slept is not slept through.
        assert!(pin!(words.stirred(seen)).poll(cx).is_ready());
    }
}
