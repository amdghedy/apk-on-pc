//! A network that is not a network: scripted answers, for the tests.

use droiddock_store::Fetch;
use std::cell::RefCell;
use std::collections::VecDeque;

/// Answers each request with whatever the test scripted, and remembers what it was asked for.
#[derive(Default)]
pub struct ScriptedFetch {
    answers: RefCell<VecDeque<Result<Vec<u8>, String>>>,
    asked: RefCell<Vec<String>>,
}

impl ScriptedFetch {
    pub fn new() -> Self {
        Self::default()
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

impl Fetch for ScriptedFetch {
    fn get_to(&mut self, url: &str, path: &std::path::Path) -> Result<u64, String> {
        let bytes = self.get(url)?;
        std::fs::write(path, &bytes)
            .map_err(|why| format!("could not write {}: {why}", path.display()))?;
        Ok(bytes.len() as u64)
    }

    fn get(&mut self, url: &str) -> Result<Vec<u8>, String> {
        self.asked.borrow_mut().push(url.to_string());
        match self.answers.borrow_mut().pop_front() {
            Some(answer) => answer,
            None => Err(String::from("the test scripted no answer for this address")),
        }
    }
}
