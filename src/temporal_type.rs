//! Validated proleptic Gregorian date, local time and UTC timestamp.
use crate::{Error,Result};
use std::{cmp::Ordering,fmt};
const DAY_US:i64=86_400_000_000;
const MIN_DAY:i32=-719162;
const MAX_DAY:i32=2932896;
const MIN_TS:i64=MIN_DAY as i64*DAY_US;
const MAX_TS:i64=(MAX_DAY as i64+1)*DAY_US-1;
fn leap(y:i32)->bool{y%4==0&&(y%100!=0||y%400==0)}
fn month_days(y:i32,m:i32)->i32{match m{1|3|5|7|8|10|12=>31,4|6|9|11=>30,2=>if leap(y){29}else{28},_=>0}}
fn days_before_year(y:i32)->i32{let n=y-1;365*n+n/4-n/100+n/400}
const EPOCH_ORDINAL:i32=719162;
fn digits(b:&[u8])->Result<i32>{
 if b.is_empty()||!b.iter().all(u8::is_ascii_digit){return Err(Error::Invalid("invalid temporal digits"));}
 b.iter().try_fold(0i32,|n,c|n.checked_mul(10).and_then(|v|v.checked_add(i32::from(*c-b'0'))).ok_or(Error::Invalid("temporal digits overflow")))
}
#[derive(Debug,Clone,Copy,PartialEq,Eq,Hash)]
pub struct Date([u8;4]);
impl Date{
 pub fn new(days:i32)->Result<Self>{if !(MIN_DAY..=MAX_DAY).contains(&days){return Err(Error::Invalid("DATE outside Gregorian years 0001..9999"));}Ok(Self(days.to_le_bytes()))}
 pub fn from_bytes(b:[u8;4])->Result<Self>{Self::new(i32::from_le_bytes(b))}
 pub fn as_bytes(&self)->&[u8;4]{&self.0}
 pub fn days(&self)->i32{i32::from_le_bytes(self.0)}
 pub fn from_ymd(y:i32,m:i32,d:i32)->Result<Self>{
  if !(1..=9999).contains(&y)||!(1..=12).contains(&m)||d<1||d>month_days(y,m){return Err(Error::Invalid("invalid Gregorian date"));}
  let ordinal=days_before_year(y)+(1..m).map(|m|month_days(y,m)).sum::<i32>()+d-1;
  Self::new(ordinal-EPOCH_ORDINAL)
 }
 pub fn parse(s:&str)->Result<Self>{
  let b=s.as_bytes();if b.len()!=10||b[4]!=b'-'||b[7]!=b'-'{return Err(Error::Invalid("DATE requires YYYY-MM-DD"));}
  Self::from_ymd(digits(&b[..4])?,digits(&b[5..7])?,digits(&b[8..])?)
 }
 pub fn ymd(&self)->(i32,i32,i32){
  let ordinal=self.days()+EPOCH_ORDINAL;let(mut lo,mut hi)=(1,10_000);
  while lo+1<hi{let mid=(lo+hi)/2;if days_before_year(mid)<=ordinal{lo=mid;}else{hi=mid;}}
  let y=lo;let mut d=ordinal-days_before_year(y);let mut m=1;
  while d>=month_days(y,m){d-=month_days(y,m);m+=1;}
  (y,m,d+1)
 }
}
impl Ord for Date{fn cmp(&self,o:&Self)->Ordering{self.days().cmp(&o.days())}}
impl PartialOrd for Date{fn partial_cmp(&self,o:&Self)->Option<Ordering>{Some(self.cmp(o))}}
impl fmt::Display for Date{fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{let(y,m,d)=self.ymd();write!(f,"{y:04}-{m:02}-{d:02}")}}

#[derive(Debug,Clone,Copy,PartialEq,Eq,Hash)]
pub struct Time([u8;8]);
impl Time{
 pub fn new(microseconds:u64)->Result<Self>{if microseconds>=DAY_US as u64{return Err(Error::Invalid("time outside day"));}Ok(Self(microseconds.to_le_bytes()))}
 pub fn from_bytes(b:[u8;8])->Result<Self>{Self::new(u64::from_le_bytes(b))}
 pub fn as_bytes(&self)->&[u8;8]{&self.0}
 pub fn micros(&self)->u64{u64::from_le_bytes(self.0)}
 pub fn from_hms(h:i32,m:i32,s:i32,us:u32)->Result<Self>{
  if !(0..24).contains(&h)||!(0..60).contains(&m)||!(0..60).contains(&s)||us>=1_000_000{return Err(Error::Invalid("invalid time; leap seconds not supported"));}
  Self::new(((h*3600+m*60+s)as u64)*1_000_000+u64::from(us))
 }
 pub fn parse(s:&str)->Result<Self>{
  let b=s.as_bytes();if b.len()<8||b.len()>15||b[2]!=b':'||b[5]!=b':'{return Err(Error::Invalid("TIME requires HH:MM:SS[.ffffff]"));}
  let us=if b.len()==8{0}else{
   if b[8]!=b'.'{return Err(Error::Invalid("invalid TIME fraction"));}
   let f=&b[9..];if f.is_empty()||f.len()>6{return Err(Error::Invalid("TIME fraction precision 1..6"));}
   (digits(f)? as u32)*10u32.pow(6-f.len()as u32)
  };
  Self::from_hms(digits(&b[..2])?,digits(&b[3..5])?,digits(&b[6..8])?,us)
 }
}
impl Ord for Time{fn cmp(&self,o:&Self)->Ordering{self.micros().cmp(&o.micros())}}
impl PartialOrd for Time{fn partial_cmp(&self,o:&Self)->Option<Ordering>{Some(self.cmp(o))}}
impl fmt::Display for Time{fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{
 let n=self.micros();let s=n/1_000_000;let sub=n%1_000_000;
 write!(f,"{:02}:{:02}:{:02}",s/3600,s/60%60,s%60)?;
 if sub!=0{let frac=format!("{sub:06}");write!(f,".{}",frac.trim_end_matches('0'))?;}Ok(())
}}

#[derive(Debug,Clone,Copy,PartialEq,Eq,Hash)]
pub struct Timestamp([u8;8]);
impl Timestamp{
 pub fn new(microseconds:i64)->Result<Self>{if !(MIN_TS..=MAX_TS).contains(&microseconds){return Err(Error::Invalid("UTC TIMESTAMP outside years 0001..9999"));}Ok(Self(microseconds.to_le_bytes()))}
 pub fn from_bytes(b:[u8;8])->Result<Self>{Self::new(i64::from_le_bytes(b))}
 pub fn as_bytes(&self)->&[u8;8]{&self.0}
 pub fn micros(&self)->i64{i64::from_le_bytes(self.0)}
 pub fn from_local(date:Date,time:Time,offset_minutes:i32)->Result<Self>{
  if !(-14*60..=14*60).contains(&offset_minutes){return Err(Error::Invalid("timezone offset exceeds 14 hours"));}
  let n=i64::from(date.days()).checked_mul(DAY_US).and_then(|d|d.checked_add(time.micros()as i64)).and_then(|d|d.checked_sub(i64::from(offset_minutes)*60_000_000)).ok_or(Error::Invalid("timestamp overflow"))?;
  Self::new(n)
 }
 pub fn parse(s:&str)->Result<Self>{
  let b=s.as_bytes();if !s.is_ascii()||b.len()<20||b.len()>32||b[10]!=b'T'{return Err(Error::Invalid("TIMESTAMP requires ISO date T time and explicit offset"));}
  let date=Date::parse(&s[..10])?;
  let (end,offset)=if b[b.len()-1]==b'Z'{(b.len()-1,0)}else{
   let i=b.len().checked_sub(6).ok_or(Error::Invalid("timestamp offset"))?;
   if i<19||!matches!(b[i],b'+'|b'-')||b[i+3]!=b':'{return Err(Error::Invalid("timestamp offset requires Z or +/-HH:MM"));}
   let h=digits(&b[i+1..i+3])?;let m=digits(&b[i+4..])?;
   if h>14||m>=60||h==14&&m!=0||b[i]==b'-'&&h==0&&m==0{return Err(Error::Invalid("invalid or unknown timestamp offset"));}
   (i,(h*60+m)*if b[i]==b'-'{-1}else{1})
  };
  let time=Time::parse(&s[11..end])?;Self::from_local(date,time,offset)
 }
 pub fn utc_parts(&self)->(Date,Time){
  let n=self.micros();let days=n.div_euclid(DAY_US)as i32;let rem=n.rem_euclid(DAY_US)as u64;
  (Date(days.to_le_bytes()),Time(rem.to_le_bytes()))
 }
}
impl Ord for Timestamp{fn cmp(&self,o:&Self)->Ordering{self.micros().cmp(&o.micros())}}
impl PartialOrd for Timestamp{fn partial_cmp(&self,o:&Self)->Option<Ordering>{Some(self.cmp(o))}}
impl fmt::Display for Timestamp{fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{let(d,t)=self.utc_parts();write!(f,"{d}T{t}Z")}}

#[cfg(test)]
mod tests{
 use super::*;
 #[test]
 fn every_gregorian_date_roundtrips_and_is_monotonic(){
  let mut day=MIN_DAY;
  for y in 1..=9999{
   // Independent month table for exhaustive ordinal continuity.
   let feb=if y%400==0||y%4==0&&y%100!=0{29}else{28};
   let months=[31,feb,31,30,31,30,31,31,30,31,30,31];
   for(m,count)in months.iter().enumerate(){for d in 1..=*count{
    let date=Date::from_ymd(y,m as i32+1,d).unwrap();assert_eq!(date.days(),day);assert_eq!(date.ymd(),(y,m as i32+1,d));day+=1;
   }}
  }
  assert_eq!(day,MAX_DAY+1);
 }
 #[test]
 fn strict_bounds_offsets_and_timestamp_property(){
  assert_eq!(Date::parse("0001-01-01").unwrap().days(),MIN_DAY);
  assert_eq!(Date::parse("1970-01-01").unwrap().days(),0);
  assert_eq!(Date::parse("9999-12-31").unwrap().days(),MAX_DAY);
  for s in ["0000-01-01","10000-01-01","1900-02-29","2100-02-29","2026-04-31","2026-00-01","2026-01-00","2026/01/01","2026-1-01"]{assert!(Date::parse(s).is_err(),"{s}");}
  assert!(Date::parse("2000-02-29").is_ok());
  assert_eq!(Time::parse("00:00:00").unwrap().micros(),0);
  assert_eq!(Time::parse("23:59:59.999999").unwrap().micros(),DAY_US as u64-1);
  assert_eq!(Time::parse("12:34:56.120000").unwrap().to_string(),"12:34:56.12");
  for s in ["24:00:00","23:59:60","00:60:00","00:00:00.","00:00:00.0000001","0:00:00","00:00:00Z"]{assert!(Time::parse(s).is_err(),"{s}");}
  assert_eq!(Timestamp::parse("1969-12-31T23:59:59.999999Z").unwrap().micros(),-1);
  assert_eq!(Timestamp::parse("1970-01-01T06:30:00+06:30").unwrap().micros(),0);
  assert_eq!(Timestamp::parse("1969-12-31T19:00:00-05:00").unwrap().micros(),0);
  assert_eq!(Timestamp::parse("0001-01-01T00:00:00Z").unwrap().micros(),MIN_TS);
  assert_eq!(Timestamp::parse("9999-12-31T23:59:59.999999Z").unwrap().micros(),MAX_TS);
  for s in ["1970-01-01T00:00:00","1970-01-01 00:00:00Z","1970-01-01T00:00:00-00:00","1970-01-01T00:00:00+14:01","1970-01-01T00:00:00+15:00","1970-01-01T00:00:00+05:60","0001-01-01T00:00:00+14:00","9999-12-31T23:59:59-14:00","1970-01-01T00:00:60Z","1970-01-01T00:00:00.1234567Z"]{assert!(Timestamp::parse(s).is_err(),"{s}");}
  assert!(Date::new(MIN_DAY-1).is_err());assert!(Time::new(DAY_US as u64).is_err());assert!(Timestamp::new(MAX_TS+1).is_err());
  let mut seed=0x789abcde01234567u64;
  for _ in 0..100_000{
   seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1);
   let days=MIN_DAY+(seed%((MAX_DAY-MIN_DAY)as u64+1))as i32;let date=Date::new(days).unwrap();
   let t=Time::new(seed.rotate_left(23)%(DAY_US as u64)).unwrap();let offset=(seed%1681)as i32-840;
   let expected=i64::from(days)*DAY_US+t.micros()as i64-i64::from(offset)*60_000_000;
   match Timestamp::from_local(date,t,offset){
    Ok(ts)=>{assert_eq!(ts.micros(),expected);assert_eq!(Timestamp::parse(&ts.to_string()).unwrap(),ts);assert_eq!(Date::from_bytes(*date.as_bytes()).unwrap(),date);assert_eq!(Time::parse(&t.to_string()).unwrap(),t);}
    Err(_)=>assert!(!(MIN_TS..=MAX_TS).contains(&expected)),
   }
  }
 }
}
