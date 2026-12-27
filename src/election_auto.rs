//! Opt-in local operator election/contact loop. Current-term majority
//! commits remain mandatory for every write; heartbeat is not a lease.
use crate::{Error,Result,consensus_election::{NodeId,Request,NodeState},server::{ElectionControl,ReplicationReport}};
use std::{sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}},thread,time::{Duration,Instant}};
fn invalid(s:&'static str)->Error{Error::Invalid(s)}
#[derive(Clone,Copy,Debug)]
pub struct AutoConfig{pub heartbeat:Duration,pub election_min:Duration,pub election_max:Duration}
impl Default for AutoConfig{
    fn default()->Self{Self{heartbeat:Duration::from_millis(600),election_min:Duration::from_millis(2400),election_max:Duration::from_millis(4200)}}
}
impl AutoConfig{
    fn validate(self)->Result<Self>{
        if !(Duration::from_millis(200)..=Duration::from_secs(2)).contains(&self.heartbeat)||self.election_min<self.heartbeat*3||
            self.election_max<self.election_min||self.election_max>Duration::from_secs(30){return Err(invalid("automatic election/contact timing bounds"));}Ok(self)
    }
    fn deadline(self)->Result<Instant>{
        let mut bytes=[0;8];getrandom::getrandom(&mut bytes).map_err(|_|invalid("election jitter randomness"))?;
        let lo=self.election_min.as_millis()as u64;let hi=self.election_max.as_millis()as u64;
        Ok(Instant::now()+Duration::from_millis(lo+u64::from_ne_bytes(bytes)%(hi-lo+1)))
    }
}
#[derive(Clone,Copy,Debug)]
pub struct AutoStatus{pub term:u64,pub leader:Option<NodeId>,pub ready:bool,pub contacting_majority:bool}
struct Shared{status:AutoStatus,certificate:Option<Vec<u8>>,last_majority:Option<Instant>}
struct Leader{certificate:Vec<u8>,request:Request,sequence:u64,last_majority:Instant,next_heartbeat:Instant,ready:bool,observed_contact:bool}
/// A supervised opt-in election loop. No background socket beyond existing
/// pinned peer protocol. Status is an observation, not a fencing token.
pub struct AutoElection{control:Arc<ElectionControl>,config:AutoConfig,shared:Mutex<Shared>}
impl AutoElection{
    pub fn new(control:Arc<ElectionControl>,config:AutoConfig)->Result<Self>{
        let config=config.validate()?;let s=control.state()?;
        if !control.replicated_log_enabled()?{return Err(invalid("automatic election requires activated replicated log"));}
        Ok(Self{control,config,shared:Mutex::new(Shared{status:AutoStatus{term:s.term,leader:None,ready:false,contacting_majority:false},certificate:None,last_majority:None})})
    }
    pub fn status(&self)->Result<AutoStatus>{
        let s=self.control.state()?;let shared=self.shared.lock().map_err(|_|Error::Poisoned)?;let mut status=shared.status;
        if status.term!=s.term{status.term=s.term;status.leader=None;status.ready=false;status.contacting_majority=false;}
        if shared.last_majority.is_none_or(|t|t.elapsed()>self.config.election_max){status.ready=false;status.contacting_majority=false;}
        Ok(status)
    }
    pub fn replicate(&self,payload:&[u8])->Result<ReplicationReport>{
        let certificate={let shared=self.shared.lock().map_err(|_|Error::Poisoned)?;
            if !shared.status.ready||!shared.status.contacting_majority||shared.last_majority.is_none_or(|t|t.elapsed()>self.config.election_max){return Err(invalid("automatic leader not ready or majority contact expired"));}
            shared.certificate.clone().ok_or(invalid("automatic leader unavailable"))?};
        // Current self vote and a distinct durable ACK majority are still
        // checked during every operation; no heartbeat permits a write alone.
        self.control.replicate(&certificate,payload)
    }
    pub fn client_identity(&self)->[u8;16]{self.control.quorum_client_identity()}
    pub(crate) fn local_leaf_pin(&self)->Result<[u8;64]>{self.control.local_leaf_pin()}
    pub fn client_status(&self)->Result<(NodeState,crate::server::NativeApplyStatus,AutoStatus)>{
        let (state,native)=self.control.state_with_native()?;let auto=self.status()?;Ok((state,native,auto))
    }
    pub fn client_get(&self,key:u64)->Result<(Option<zeroize::Zeroizing<Vec<u8>>>,crate::consensus_election::LogPosition)>{self.control.native_value_at(key)}
    pub fn conditional_write(&self,expected:crate::consensus_election::LogPosition,payload:&[u8],resolve_only:bool)->Result<crate::server::ConditionalWrite>{
        let certificate={let shared=self.shared.lock().map_err(|_|Error::Poisoned)?;
            if !resolve_only&&shared.status.ready&&shared.status.contacting_majority&&shared.last_majority.is_some_and(|t|t.elapsed()<=self.config.election_max){
                shared.certificate.clone()
            }else{None}};
        self.control.conditional_replicate(certificate.as_deref(),expected,payload)
    }
    fn current(s:NodeState,r:Request)->bool{s.term==r.term&&s.checkpoint.node==r.candidate&&s.voted_for==Some(r.candidate)&&s.request_digest==r.request_digest()}
    fn publish(&self,term:u64,leader:Option<NodeId>,active:Option<&Leader>)->Result<()>{
        let mut shared=self.shared.lock().map_err(|_|Error::Poisoned)?;
        let majority=active.is_some_and(|l|l.observed_contact&&l.last_majority.elapsed()<=self.config.election_max);
        shared.status=AutoStatus{term,leader,ready:majority&&active.is_some_and(|l|l.ready),contacting_majority:majority};
        shared.certificate=active.map(|l|l.certificate.clone());shared.last_majority=active.map(|l|l.last_majority);Ok(())
    }
    pub fn run(&self,stop:Arc<AtomicBool>)->Result<()>{
        let mut term=self.control.state()?.term;let mut deadline=self.config.deadline()?;let mut last_hint=None;let mut active:Option<Leader>=None;
        while !stop.load(Ordering::Acquire){
            let s=self.control.state()?;
            if s.term!=term{term=s.term;deadline=self.config.deadline()?;last_hint=None;}
            if active.as_ref().is_some_and(|l|!Self::current(s,l.request)){active=None;deadline=self.config.deadline()?;}
            if let Some(l)=active.as_mut(){
                if l.next_heartbeat<=Instant::now(){
                    l.sequence=l.sequence.checked_add(1).ok_or(invalid("automatic heartbeat sequence exhausted"))?;
                    let report=self.control.heartbeat_once(&l.certificate,l.sequence);
                    match report{
                        Ok(report) if report.majority&&!report.superseded=>{
                            l.last_majority=Instant::now();l.observed_contact=true;
                            let now=self.control.state()?;
                            // Recover a prior-term inherited suffix without
                            // dropping actual prior majority-accepted data.
                            if l.request.last.index>l.request.committed.index&&now.committed.index<=l.request.last.index{
                                if self.control.resolve_inherited(&l.certificate).is_ok_and(|r|r.local_committed){l.ready=true;}
                                else{l.ready=false;}
                            }else if now.last!=now.committed{
                                if now.last.term==now.term{l.ready=self.control.try_resume_replication(now.last.index).is_ok_and(|r|r.is_some_and(|r|r.local_committed));}
                                else{l.ready=false;}
                            }else{l.ready=true;}
                            // Peer's independently signed receipt advertises
                            // a committed position. Only transfer when it is
                            // an exact prefix of our authenticated local log.
                            let state=self.control.state()?;
                            for peer in report.peers{
                                if peer.committed.index<state.committed.index&&self.control.committed_position_at(peer.committed.index).is_ok_and(|pos|pos==peer.committed){
                                    let _=self.control.catchup_peer(peer.node,peer.committed.index+1,4);
                                }else if peer.committed.index>state.committed.index||
                                    peer.committed.index==state.committed.index&&peer.committed!=state.committed{
                                    // Unexpected proven progress/fork: don't
                                    // advertise a ready local writer.
                                    l.ready=false;
                                }
                            }
                        }
                        _=>{l.ready=false;}
                    }
                    if self.control.native_status().is_ok_and(|n|n.enabled&&!n.healthy){l.ready=false;}
                    l.next_heartbeat=Instant::now()+self.config.heartbeat;
                }
                if l.last_majority.elapsed()>self.config.election_max{active=None;deadline=self.config.deadline()?;}
            }
            if active.is_none(){
                if let Ok(Some(h))=self.control.heartbeat_hint(){
                    let identity=(h.term,h.leader,h.sequence);
                    if last_hint!=Some(identity){deadline=self.config.deadline()?;last_hint=Some(identity);}
                }
                if Instant::now()>=deadline{
                    if let Ok(report)=self.control.campaign(false){
                        if let Some(certificate)=report.certificate{
                            let request=self.control.verified_election(&certificate)?;
                            let state=self.control.state()?;
                            if Self::current(state,request){
                                term=state.term;active=Some(Leader{certificate,request,sequence:0,last_majority:Instant::now(),next_heartbeat:Instant::now(),ready:false,observed_contact:false});
                            }
                        }
                    }
                    deadline=self.config.deadline()?;
                }
            }
            let state=self.control.state()?;
            let leader=active.as_ref().map(|l|l.request.candidate).or_else(||self.control.heartbeat_hint().ok().flatten().map(|h|h.leader));
            self.publish(state.term,leader,active.as_ref())?;
            thread::sleep(Duration::from_millis(25));
        }
        self.publish(self.control.state()?.term,None,None)
    }
}
