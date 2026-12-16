//! A network that is not a network: scripted answers, for the tests.

use droiddock_store::Fetch;
use std::cell::RefCell;
use std::collections::VecDeque;

/// Answers each request with whatever the test scripted, and remembers what it was asked for.
#[derive(Default)]
pub struct ScriptedFetch {
    answers: RefCell<VecDeque<Result<Vec<u8>, String>>>,
    asked: RefCell<Vec<String>>,
    resumed: RefCell<Vec<(String, u64)>>,
    honours_range: std::cell::Cell<bool>,
}

impl ScriptedFetch {
    pub fn new() -> Self {
        let fetch = Self::default();
        // A server that does what it is asked, unless a test says otherwise.
        fetch.honours_range.set(true);
        fetch
    }

    /// Answer the next request with these bytes.
    pub fn with_bytes(self, bytes: Vec<u8>) -> Self {
        self.answers.borrow_mut().push_back(Ok(bytes));
        self
    }

    /// Fail the next request with this sentence.
    pub fn with_error(self, why: &str) -> Self {
        self.answers.borrow_mut().push_back(Err(why.to_string()));
        self
    }

    /// Answer the next request by writing these bytes to the file it is given.
    pub fn with_file_bytes(self, bytes: &[u8]) -> Self {
        self.answers.borrow_mut().push_back(Ok(bytes.to_vec()));
        self
    }

    /// Every address asked for, in order.
    pub fn asked(&self) -> Vec<String> {
        self.asked.borrow().clone()
    }
}

impl ScriptedFetch {
    /// Every continuation asked for, as (address, byte it was asked to carry on from).
    pub fn resumed(&self) -> Vec<(String, u64)> {
        self.resumed.borrow().clone()
    }

    /// What a server does when it is asked to carry on from a point: hand over the rest of these
    /// bytes, or answer with all of them because it does not do ranges.
    pub fn with_resume_of(self, whole: &[u8], honours_range: bool) -> Self {
        self.honours_range.set(honours_range);
        self.answers.borrow_mut().push_back(Ok(whole.to_vec()));
        self
    }
}

impl Fetch for ScriptedFetch {
    fn resume_to(
        &mut self,
        url: &str,
        path: &std::path::Path,
        from: u64,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<droiddock_store::Continued, String> {
        self.resumed.borrow_mut().push((url.to_string(), from));
        let whole = self.get(url)?;
        let start = if self.honours_range.get() { from } else { 0 };
        let rest: &[u8] = whole.get(start as usize..).unwrap_or(&[]);
        use std::io::Write;
        let mut file = if start == 0 {
            std::fs::File::create(path)
        } else {
            std::fs::OpenOptions::new().append(true).create(true).open(path)
        }
        .map_err(|why| format!("could not write {}: {why}", path.display()))?;
        let mut written = 0u64;
        for piece in rest.chunks((rest.len() / 2).max(1)) {
            file.write_all(piece)
                .map_err(|why| format!("could not write {}: {why}", path.display()))?;
            written += piece.len() as u64;
            progress(start + written, start + rest.len() as u64);
        }
        Ok(droiddock_store::Continued {
            started_at: start,
            written,
            total: Some(whole.len() as u64),
        })
    }

    fn get_to(
        &mut self,
        url: &str,
        path: &std::path::Path,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<u64, String> {
        let bytes = self.get(url)?;
        // In two pieces, the way a real download arrives in many, so a test can see the count move.
        let half = bytes.len() / 2;
        let mut written = 0u64;
        let mut file = std::fs::File::create(path)
            .map_err(|why| format!("could not write {}: {why}", path.display()))?;
        for piece in [&bytes[..half], &bytes[half..]] {
            use std::io::Write;
            file.write_all(piece)
                .map_err(|why| format!("could not write {}: {why}", path.display()))?;
            written += piece.len() as u64;
            progress(written, bytes.len() as u64);
        }
        Ok(written)
    }

    fn get(&mut self, url: &str) -> Result<Vec<u8>, String> {
        self.asked.borrow_mut().push(url.to_string());
        match self.answers.borrow_mut().pop_front() {
            Some(answer) => answer,
            None => Err(String::from("the test scripted no answer for this address")),
        }
    }
}
