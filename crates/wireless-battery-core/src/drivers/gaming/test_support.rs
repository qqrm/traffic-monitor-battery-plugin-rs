//! Scripted transport exercises production pollers without hardware.
#![allow(dead_code)]
use crate::{
    device::{DriverMemory, PollContext},
    hid::{AccessMode, HidBackend, HidCollection, HidIo},
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    io,
    sync::{Arc, Mutex},
};
#[derive(Debug, PartialEq, Eq, Clone)]
pub enum Op {
    Open(AccessMode),
    Write(Vec<u8>),
    SetFeature(Vec<u8>),
    GetFeature(u8),
    GetInput(u8),
    SetOutput(Vec<u8>),
    Flush,
}
#[derive(Default)]
pub struct State {
    pub reads: VecDeque<Vec<u8>>,
    pub features: VecDeque<Vec<u8>>,
    pub inputs: VecDeque<Vec<u8>>,
    pub output_replies: VecDeque<Vec<u8>>,
    pub on_write: BTreeMap<Vec<u8>, Vec<Vec<u8>>>,
    pub delays: Vec<u32>,
    pub calls: Vec<Op>,
    pub fail_open: bool,
    pub fail_write: bool,
}
pub struct Backend {
    pub colls: Vec<HidCollection>,
    pub state: Arc<Mutex<State>>,
}
impl Backend {
    pub fn new(colls: Vec<HidCollection>, reads: Vec<Vec<u8>>) -> Self {
        Self {
            colls,
            state: Arc::new(Mutex::new(State {
                reads: reads.into(),
                ..State::default()
            })),
        }
    }
    pub fn run(
        &self,
        poll: fn(&mut PollContext<'_>),
    ) -> (Vec<crate::device::DeviceStatus>, BTreeSet<(u16, u16)>) {
        let mut memory = DriverMemory::default();
        self.run_at(poll, &mut memory, 100_000)
    }
    pub fn run_at(
        &self,
        poll: fn(&mut PollContext<'_>),
        memory: &mut DriverMemory,
        now_ms: u64,
    ) -> (Vec<crate::device::DeviceStatus>, BTreeSet<(u16, u16)>) {
        let ignored = BTreeSet::new();
        let mut ctx = PollContext {
            colls: self.colls.clone(),
            claimed: BTreeSet::new(),
            bt_containers: BTreeSet::new(),
            out: Vec::new(),
            backend: self,
            memory,
            now_ms,
            ignored: &ignored,
        };
        poll(&mut ctx);
        (ctx.out, ctx.claimed)
    }
}
struct Io(Arc<Mutex<State>>);
fn timeout() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "script exhausted")
}
impl HidBackend for Backend {
    fn enumerate(&self) -> io::Result<Vec<HidCollection>> {
        Ok(self.colls.clone())
    }
    fn open(&self, _: &HidCollection, access: AccessMode) -> io::Result<Box<dyn HidIo>> {
        let mut s = self.state.lock().unwrap();
        s.calls.push(Op::Open(access));
        if s.fail_open {
            Err(io::Error::new(io::ErrorKind::PermissionDenied, "fixture"))
        } else {
            Ok(Box::new(Io(self.state.clone())))
        }
    }
}
impl HidIo for Io {
    fn delay(&mut self, millis: u32) {
        self.0.lock().unwrap().delays.push(millis);
    }
    fn write_timeout(&mut self, data: &[u8], _: u32) -> io::Result<()> {
        let mut s = self.0.lock().unwrap();
        s.calls.push(Op::Write(data.to_vec()));
        if s.fail_write {
            return Err(timeout());
        }
        if let Some(replies) = s.on_write.get(data).cloned() {
            s.reads.extend(replies);
        }
        Ok(())
    }
    fn read(&mut self, _: u32) -> io::Result<Vec<u8>> {
        self.0.lock().unwrap().reads.pop_front().ok_or_else(timeout)
    }
    fn set_feature(&mut self, data: &[u8]) -> io::Result<()> {
        let mut s = self.0.lock().unwrap();
        s.calls.push(Op::SetFeature(data.to_vec()));
        if s.fail_write { Err(timeout()) } else { Ok(()) }
    }
    fn get_feature(&mut self, id: u8) -> io::Result<Vec<u8>> {
        let mut s = self.0.lock().unwrap();
        s.calls.push(Op::GetFeature(id));
        s.features.pop_front().ok_or_else(timeout)
    }
    fn get_input_report(&mut self, id: u8) -> io::Result<Vec<u8>> {
        let mut s = self.0.lock().unwrap();
        s.calls.push(Op::GetInput(id));
        s.inputs.pop_front().ok_or_else(timeout)
    }
    fn set_output_and_read(&mut self, data: &[u8], _: u32) -> io::Result<Vec<u8>> {
        let mut s = self.0.lock().unwrap();
        s.calls.push(Op::SetOutput(data.to_vec()));
        s.output_replies.pop_front().ok_or_else(timeout)
    }
    fn flush(&mut self) {
        self.0.lock().unwrap().calls.push(Op::Flush);
    }
}
