//! Explicit bounded resource presets. These are cooperating engine budgets,
//! not a process-wide OS RAM/CPU quota or guaranteed latency.
use crate::{Db,Result,Error,relational::RelDb,dense::DenseDb,sql::QueryControl};
use std::{sync::{Arc,atomic::AtomicBool},time::Duration};
const MIB:usize=1024*1024;
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum ResourceProfile{Mobile,Desktop,Server,HighPerformance,EnterpriseCluster}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct ResourceLimits{
    pub read_cache_bytes:usize,pub dirty_staging_bytes:usize,
    pub query_work:u64,pub query_timeout:Duration,pub max_connections:usize,
    pub max_auth_inflight:usize,pub max_value_bytes:usize,
    pub max_query_rows:u32,pub max_query_bytes:u32,
}
impl ResourceProfile{
    pub fn parse(s:&str)->Result<Self>{match s{
        "mobile"|"low-memory"=>Ok(Self::Mobile),"desktop"=>Ok(Self::Desktop),
        "server"=>Ok(Self::Server),"high-performance"=>Ok(Self::HighPerformance),
        "enterprise-cluster"=>Ok(Self::EnterpriseCluster),_=>Err(Error::Invalid("unknown resource profile"))
    }}
    pub fn limits(self)->ResourceLimits{
        let (read,dirty,work,secs,connections,auth,value,rows,query)=match self{
            Self::Mobile=>(2,2,1_000_000,5,2,1,1,100,1),
            Self::Desktop=>(8,8,10_000_000,30,8,2,1,1000,4),
            Self::Server=>(16,16,50_000_000,60,16,4,2,4000,8),
            Self::HighPerformance=>(32,32,100_000_000,90,24,4,4,8000,12),
            Self::EnterpriseCluster=>(64,64,250_000_000,120,32,4,4,10000,16),
        };
        ResourceLimits{read_cache_bytes:read*MIB,dirty_staging_bytes:dirty*MIB,query_work:work,query_timeout:Duration::from_secs(secs),
            max_connections:connections,max_auth_inflight:auth,max_value_bytes:value*MIB,max_query_rows:rows,max_query_bytes:(query*MIB)as u32}
    }
    pub fn configure_raw(self,db:&mut Db)->Result<()>{
        let l=self.limits();db.configure_buffers(l.read_cache_bytes,l.dirty_staging_bytes)
    }
    pub fn configure_relational(self,db:&mut RelDb)->Result<()>{
        let l=self.limits();db.configure_buffers(l.read_cache_bytes,l.dirty_staging_bytes)
    }
    pub fn configure_dense(self,db:&mut DenseDb)->Result<()>{let l=self.limits();db.configure_buffers(l.read_cache_bytes,l.dirty_staging_bytes)}
    pub fn query_control(self,cancel:Option<Arc<AtomicBool>>)->Result<QueryControl>{
        let l=self.limits();QueryControl::new(Some(l.query_timeout),Some(l.query_work),cancel)
    }
    #[cfg(feature="server")]
    pub fn server_options(self)->crate::server::Options{
        let l=self.limits();crate::server::Options{
            max_connections:l.max_connections,max_auth_inflight:l.max_auth_inflight,max_value_bytes:l.max_value_bytes,
            max_query_rows:l.max_query_rows,max_query_bytes:l.max_query_bytes,query_timeout:l.query_timeout,max_query_work:l.query_work,
            ..Default::default()
        }
    }
}
