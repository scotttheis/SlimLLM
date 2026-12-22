//! The spelling checker that comes with Windows (`ISpellChecker`), in the user's language or
//! US English. Its COM objects stay on one thread of their own; questions go over a channel.

#[cfg(windows)]
pub(super) use windows_checker::SystemSpelling;

#[cfg(windows)]
mod windows_checker {
    use std::sync::mpsc::{self, Receiver, Sender};

    use windows::Win32::Globalization::{
        GetUserDefaultLocaleName, ISpellChecker, ISpellCheckerFactory, ISpellingError,
        SpellCheckerFactory,
    };
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    };
    use windows::core::{HSTRING, PWSTR};

    enum Question {
        Check(String, Sender<bool>),
        Suggest(String, usize, Sender<Vec<String>>),
    }

    pub(crate) struct SystemSpelling {
        questions: Sender<Question>,
        language: String,
    }

    impl SystemSpelling {
        /// `None` when Windows has no checker for the user's language or for US English.
        pub(crate) fn start() -> Option<Self> {
            let (questions, asked) = mpsc::channel();
            let (ready, opened) = mpsc::channel();
            std::thread::Builder::new()
                .name("slimllm-system-spelling".into())
                .spawn(move || serve(&ready, &asked))
                .ok()?;
            let language = opened.recv().ok()?;
            Some(Self {
                questions,
                language,
            })
        }

        pub(crate) fn language(&self) -> &str {
            &self.language
        }

        /// True when the checker cannot answer: better no mark than a wrong one.
        pub(crate) fn is_correct(&self, word: &str) -> bool {
            let (reply, answer) = mpsc::channel();
            let _ = self.questions.send(Question::Check(word.to_owned(), reply));
            answer.recv().unwrap_or(true)
        }

        pub(crate) fn suggest(&self, word: &str, max: usize) -> Vec<String> {
            let (reply, answer) = mpsc::channel();
            let question = Question::Suggest(word.to_owned(), max, reply);
            let _ = self.questions.send(question);
            answer.recv().unwrap_or_default()
        }
    }

    /// The thread's work: opens the checker, says which language, then answers until the
    /// `SystemSpelling` is dropped.
    fn serve(ready: &Sender<String>, asked: &Receiver<Question>) {
        // SAFETY: first COM call of this thread; the thread ends with the process or the
        // checker's owner, so there is no matching CoUninitialize to get wrong.
        if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
            return;
        }
        let Some((checker, language)) = open() else {
            return;
        };
        if ready.send(language).is_err() {
            return;
        }
        while let Ok(question) = asked.recv() {
            match question {
                Question::Check(word, reply) => {
                    let _ = reply.send(check(&checker, &word));
                }
                Question::Suggest(word, max, reply) => {
                    let _ = reply.send(suggest(&checker, &word, max));
                }
            }
        }
    }

    fn open() -> Option<(ISpellChecker, String)> {
        // SAFETY: plain COM creation of the Windows spelling factory on an initialized thread.
        let factory: ISpellCheckerFactory =
            unsafe { CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER) }.ok()?;
        let mut name = [0u16; 85]; // LOCALE_NAME_MAX_LENGTH
        // SAFETY: the buffer is passed with its length.
        let length = unsafe { GetUserDefaultLocaleName(&mut name) };
        let user = usize::try_from(length)
            .ok()
            .filter(|&n| n > 1)
            .map(|n| String::from_utf16_lossy(&name[..n - 1]));
        user.into_iter()
            .chain(["en-US".to_owned()])
            .find_map(|language| {
                let tag = HSTRING::from(&language);
                // SAFETY: COM calls on the factory made above, with a valid string.
                let supported = unsafe { factory.IsSupported(&tag) }.ok()?.as_bool();
                if !supported {
                    return None;
                }
                // SAFETY: as above.
                let checker = unsafe { factory.CreateSpellChecker(&tag) }.ok()?;
                Some((checker, language))
            })
    }

    fn check(checker: &ISpellChecker, word: &str) -> bool {
        // SAFETY: COM call with a valid string.
        let Ok(errors) = (unsafe { checker.Check(&HSTRING::from(word)) }) else {
            return true;
        };
        let mut error: Option<ISpellingError> = None;
        // SAFETY: the out pointer is a live local.
        let _ = unsafe { errors.Next(&mut error) };
        error.is_none()
    }

    fn suggest(checker: &ISpellChecker, word: &str, max: usize) -> Vec<String> {
        // SAFETY: COM call with a valid string.
        let Ok(list) = (unsafe { checker.Suggest(&HSTRING::from(word)) }) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        while found.len() < max {
            let mut next = [PWSTR::null()];
            // SAFETY: room for one string, as the slice says.
            let _ = unsafe { list.Next(&mut next, None) };
            if next[0].is_null() {
                break;
            }
            // SAFETY: a NUL-terminated string the enumerator allocated for us to free.
            if let Ok(text) = unsafe { next[0].to_string() } {
                found.push(text);
            }
            // SAFETY: freeing that same allocation, once.
            unsafe { CoTaskMemFree(Some(next[0].0.cast_const().cast())) };
        }
        found
    }
}

/// Elsewhere there is no system checker.
#[cfg(not(windows))]
pub(super) struct SystemSpelling;

#[cfg(not(windows))]
impl SystemSpelling {
    pub(crate) fn start() -> Option<Self> {
        None
    }

    pub(crate) fn language(&self) -> &str {
        ""
    }

    pub(crate) fn is_correct(&self, _word: &str) -> bool {
        true
    }

    pub(crate) fn suggest(&self, _word: &str, _max: usize) -> Vec<String> {
        Vec::new()
    }
}
