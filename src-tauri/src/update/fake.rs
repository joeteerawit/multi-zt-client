//! A fake source of releases for tests: it answers checks from a list and counts installs.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use super::{Failure, Package, Release, Source, lock};

#[derive(Clone)]
pub enum Answer {
    Newest,
    Newer {
        download: Result<(), Failure>,
        install: Result<(), String>,
    },
    Fails(Failure),
}

#[derive(Default)]
pub struct Fake {
    answers: Mutex<VecDeque<Answer>>,
    checks: AtomicUsize,
    installs: Arc<AtomicUsize>,
}

impl Fake {
    pub fn answering(answers: Vec<Answer>) -> Arc<Fake> {
        Arc::new(Fake {
            answers: Mutex::new(answers.into()),
            ..Fake::default()
        })
    }

    pub fn checks(&self) -> usize {
        self.checks.load(Ordering::SeqCst)
    }

    pub fn installs(&self) -> usize {
        self.installs.load(Ordering::SeqCst)
    }
}

impl Source for Fake {
    fn check(&self) -> Result<Option<Box<dyn Release>>, Failure> {
        self.checks.fetch_add(1, Ordering::SeqCst);
        match lock(&self.answers).pop_front().unwrap_or(Answer::Newest) {
            Answer::Newest => Ok(None),
            Answer::Newer { download, install } => Ok(Some(Box::new(FakeRelease {
                download,
                install,
                installs: self.installs.clone(),
            }))),
            Answer::Fails(failure) => Err(failure),
        }
    }
}

struct FakeRelease {
    download: Result<(), Failure>,
    install: Result<(), String>,
    installs: Arc<AtomicUsize>,
}

impl Release for FakeRelease {
    fn version(&self) -> String {
        "0.2.0".into()
    }

    fn notes(&self) -> String {
        "- Something new.".into()
    }

    fn download(self: Box<Self>) -> Result<Box<dyn Package>, Failure> {
        self.download.clone()?;
        Ok(Box::new(FakePackage {
            install: self.install,
            installs: self.installs,
        }))
    }
}

struct FakePackage {
    install: Result<(), String>,
    installs: Arc<AtomicUsize>,
}

impl Package for FakePackage {
    fn install(&self) -> Result<(), String> {
        self.installs.fetch_add(1, Ordering::SeqCst);
        self.install.clone()
    }
}
