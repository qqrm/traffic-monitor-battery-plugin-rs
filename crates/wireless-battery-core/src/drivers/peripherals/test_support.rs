//! Scripted per-collection transport. Fixtures represent future replies, so Flush only records.
use super::*;
use crate::device::DriverMemory;
use crate::hid::HidBackend;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::io;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    Open(HidCollection, AccessMode),
    Write(String, Vec<u8>, u32),
    Read(String, u32),
    SetFeature(String, Vec<u8>),
    GetFeature(String, u8),
    GetInput(String, u8),
    SetOutput(String, Vec<u8>, u32),
    Delay(String, u32),
    Flush(String),
}
#[derive(Default)]
pub struct Script {
    pub reads: VecDeque<Vec<u8>>,
    pub features: VecDeque<Vec<u8>>,
    pub inputs: VecDeque<Vec<u8>>,
    pub output_replies: VecDeque<Vec<u8>>,
    pub write_bursts: VecDeque<Vec<Vec<u8>>>,
    pub fail_open: bool,
    pub fail_write: bool,
    pub fail_set_feature: bool,
}
#[derive(Default)]
struct State {
    scripts: HashMap<String, Script>,
    ops: Vec<Op>,
}
#[derive(Default, Clone)]
pub struct MockBackend(Arc<Mutex<State>>);
fn timeout() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "end of scripted replies")
}
struct MockIo {
    backend: MockBackend,
    path: String,
}
impl MockBackend {
    pub fn script(&self, path: &str, edit: impl FnOnce(&mut Script)) {
        edit(
            self.0
                .lock()
                .unwrap()
                .scripts
                .entry(path.into())
                .or_default(),
        );
    }
    pub fn ops(&self) -> Vec<Op> {
        self.0.lock().unwrap().ops.clone()
    }
    pub fn clear_ops(&self) {
        self.0.lock().unwrap().ops.clear();
    }
    pub fn opened(&self) -> Vec<(HidCollection, AccessMode)> {
        self.ops()
            .into_iter()
            .filter_map(|o| match o {
                Op::Open(c, m) => Some((c, m)),
                _ => None,
            })
            .collect()
    }
    pub fn writes(&self) -> Vec<(String, Vec<u8>, u32)> {
        self.ops()
            .into_iter()
            .filter_map(|o| match o {
                Op::Write(p, d, t) => Some((p, d, t)),
                _ => None,
            })
            .collect()
    }
    pub fn features_sent(&self) -> Vec<(String, Vec<u8>)> {
        self.ops()
            .into_iter()
            .filter_map(|o| match o {
                Op::SetFeature(p, d) => Some((p, d)),
                _ => None,
            })
            .collect()
    }
}
impl HidBackend for MockBackend {
    fn enumerate(&self) -> io::Result<Vec<HidCollection>> {
        Ok(Vec::new())
    }
    fn open(&self, c: &HidCollection, mode: AccessMode) -> io::Result<Box<dyn HidIo>> {
        let mut state = self.0.lock().unwrap();
        state.ops.push(Op::Open(c.clone(), mode));
        if state.scripts.entry(c.path.clone()).or_default().fail_open {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "scripted open failure",
            ));
        }
        Ok(Box::new(MockIo {
            backend: self.clone(),
            path: c.path.clone(),
        }))
    }
}
impl HidIo for MockIo {
    fn delay(&mut self, ms: u32) {
        self.backend
            .0
            .lock()
            .unwrap()
            .ops
            .push(Op::Delay(self.path.clone(), ms));
    }
    fn flush(&mut self) {
        self.backend
            .0
            .lock()
            .unwrap()
            .ops
            .push(Op::Flush(self.path.clone()));
    }
    fn write_timeout(&mut self, data: &[u8], ms: u32) -> io::Result<()> {
        let mut state = self.backend.0.lock().unwrap();
        state
            .ops
            .push(Op::Write(self.path.clone(), data.to_vec(), ms));
        let script = state.scripts.entry(self.path.clone()).or_default();
        if script.fail_write {
            return Err(io::Error::other("scripted write failure"));
        }
        if let Some(burst) = script.write_bursts.pop_front() {
            script.reads.extend(burst);
        }
        Ok(())
    }
    fn read(&mut self, ms: u32) -> io::Result<Vec<u8>> {
        assert!(ms > 0, "a report read must have a positive bounded timeout");
        let mut state = self.backend.0.lock().unwrap();
        state.ops.push(Op::Read(self.path.clone(), ms));
        state
            .scripts
            .entry(self.path.clone())
            .or_default()
            .reads
            .pop_front()
            .ok_or_else(timeout)
    }
    fn set_feature(&mut self, data: &[u8]) -> io::Result<()> {
        let mut state = self.backend.0.lock().unwrap();
        state
            .ops
            .push(Op::SetFeature(self.path.clone(), data.to_vec()));
        if state
            .scripts
            .entry(self.path.clone())
            .or_default()
            .fail_set_feature
        {
            Err(io::Error::other("scripted feature write failure"))
        } else {
            Ok(())
        }
    }
    fn get_feature(&mut self, id: u8) -> io::Result<Vec<u8>> {
        let mut state = self.backend.0.lock().unwrap();
        state.ops.push(Op::GetFeature(self.path.clone(), id));
        state
            .scripts
            .entry(self.path.clone())
            .or_default()
            .features
            .pop_front()
            .ok_or_else(timeout)
    }
    fn get_input_report(&mut self, id: u8) -> io::Result<Vec<u8>> {
        let mut state = self.backend.0.lock().unwrap();
        state.ops.push(Op::GetInput(self.path.clone(), id));
        state
            .scripts
            .entry(self.path.clone())
            .or_default()
            .inputs
            .pop_front()
            .ok_or_else(timeout)
    }
    fn set_output_and_read(&mut self, data: &[u8], ms: u32) -> io::Result<Vec<u8>> {
        let mut state = self.backend.0.lock().unwrap();
        state
            .ops
            .push(Op::SetOutput(self.path.clone(), data.to_vec(), ms));
        state
            .scripts
            .entry(self.path.clone())
            .or_default()
            .output_replies
            .pop_front()
            .ok_or_else(timeout)
    }
}

pub struct Rig {
    pub colls: Vec<HidCollection>,
    pub backend: MockBackend,
    pub memory: DriverMemory,
    pub claimed: BTreeSet<(u16, u16)>,
}
impl Rig {
    pub fn new(colls: Vec<HidCollection>) -> Self {
        Self {
            colls,
            backend: MockBackend::default(),
            memory: DriverMemory::default(),
            claimed: BTreeSet::new(),
        }
    }
    pub fn poll(&mut self, poll: fn(&mut PollContext<'_>)) -> Vec<DeviceStatus> {
        self.poll_at(poll, 10_000)
    }
    pub fn poll_at(&mut self, poll: fn(&mut PollContext<'_>), now_ms: u64) -> Vec<DeviceStatus> {
        let ignored = BTreeSet::new();
        let mut ctx = PollContext {
            colls: self.colls.clone(),
            ignored: &ignored,
            claimed: std::mem::take(&mut self.claimed),
            bt_containers: BTreeSet::new(),
            out: Vec::new(),
            backend: &self.backend,
            memory: &mut self.memory,
            now_ms,
        };
        poll(&mut ctx);
        self.claimed = ctx.claimed;
        ctx.out
    }
    pub fn reset_poll(&mut self) {
        self.claimed.clear();
        self.backend.clear_ops();
    }
    pub fn reads(&self, path: &str, replies: impl IntoIterator<Item = Vec<u8>>) {
        self.backend.script(path, |s| s.reads.extend(replies));
    }
    pub fn features(&self, path: &str, replies: impl IntoIterator<Item = Vec<u8>>) {
        self.backend.script(path, |s| s.features.extend(replies));
    }
}
// Keep the independently significant descriptor lengths visible at fixture call sites.
#[allow(clippy::too_many_arguments)]
pub fn collection(
    vid: u16,
    pid: u16,
    path: &str,
    page: u16,
    usage: u16,
    input: usize,
    output: usize,
    feature: usize,
) -> HidCollection {
    HidCollection {
        vid,
        pid,
        path: path.into(),
        usage_page: page,
        usage,
        in_len: input,
        out_len: output,
        feature_len: feature,
        ..Default::default()
    }
}
