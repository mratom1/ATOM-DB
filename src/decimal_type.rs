//! Canonical exact decimals: 38 significant coefficient digits, scale 0..38.
use crate::{Error,Result};
use std::{cmp::Ordering,fmt};
const MAX_COEFFICIENT:u128=10u128.pow(38)-1;
#[derive(Debug,Clone,Copy,PartialEq,Eq,Hash)]
pub struct Decimal([u8;17]);
impl Decimal{
 pub fn new(mut coefficient:i128,mut scale:u8)->Result<Self>{
  if scale>38{return Err(Error::Invalid("decimal scale exceeds 38"));}
  while scale>0&&coefficient%10==0{coefficient/=10;scale-=1;}
  if coefficient.unsigned_abs()>MAX_COEFFICIENT{return Err(Error::Invalid("decimal precision exceeds 38"));}
  let mut bytes=[0;17];bytes[..16].copy_from_slice(&coefficient.to_le_bytes());bytes[16]=scale;Ok(Self(bytes))
 }
 pub fn from_bytes(bytes:[u8;17])->Result<Self>{
  let value=Self::new(i128::from_le_bytes(bytes[..16].try_into().unwrap()),bytes[16])?;
  if value.0!=bytes{return Err(Error::Invalid("noncanonical decimal bytes"));}
  Ok(value)
 }
 pub fn as_bytes(&self)->&[u8;17]{&self.0}
 pub fn coefficient(&self)->i128{i128::from_le_bytes(self.0[..16].try_into().unwrap())}
 pub fn scale(&self)->u8{self.0[16]}
 pub fn parse(s:&str)->Result<Self>{
  let bytes=s.as_bytes();
  if bytes.is_empty()||bytes.len()>128{return Err(Error::Invalid("decimal literal length"));}
  let (negative,start)=match bytes[0]{b'-'=>(true,1),b'+'=>(false,1),_=>(false,0)};
  let b=&bytes[start..];if b.is_empty(){return Err(Error::Invalid("decimal literal"));}
  let point=b.iter().position(|c|*c==b'.');
  if let Some(i)=point{if i==0||i+1==b.len(){return Err(Error::Invalid("decimal literal shape"));}}
  if b.iter().enumerate().any(|(i,c)|!c.is_ascii_digit()&&Some(i)!=point){return Err(Error::Invalid("decimal literal digits"));}
  let mut end=b.len();let scale=if let Some(i)=point{
   while end>i+1&&b[end-1]==b'0'{end-=1;}end.saturating_sub(i+1)
  }else{0};
  if scale>38{return Err(Error::Invalid("decimal scale exceeds 38"));}
  let mut coefficient=0u128;
  for c in &b[..end]{if *c==b'.'{continue;}coefficient=coefficient.checked_mul(10).and_then(|n|n.checked_add((c-b'0')as u128)).ok_or(Error::Invalid("decimal precision exceeds 38"))?;if coefficient>MAX_COEFFICIENT{return Err(Error::Invalid("decimal precision exceeds 38"));}}
  let signed=coefficient as i128;
  Self::new(if negative{-signed}else{signed},scale as u8)
 }
}
impl Ord for Decimal{
 fn cmp(&self,other:&Self)->Ordering{
  let a=self.coefficient();let b=other.coefficient();
  let sign=a.signum().cmp(&b.signum());
  if sign!=Ordering::Equal{return sign;}
  if a==0{return Ordering::Equal;}
  if self.scale()==other.scale(){return a.cmp(&b);}
  let a_abs=a.unsigned_abs();let b_abs=b.unsigned_abs();
  let ad=a_abs.ilog10()+1;let bd=b_abs.ilog10()+1;
  let ae=ad as i32-self.scale() as i32;let be=bd as i32-other.scale() as i32;
  let cmp=ae.cmp(&be).then_with(||{
   // Equal exponent implies scaling to the longer digit length, at most 38;
   // all intermediate unsigned magnitudes remain <10^38 and fit u128.
   if ad<bd{(a_abs*10u128.pow(bd-ad)).cmp(&b_abs)}
   else{a_abs.cmp(&(b_abs*10u128.pow(ad-bd)))}
  });
  if a<0{cmp.reverse()}else{cmp}
 }
}
impl PartialOrd for Decimal{fn partial_cmp(&self,other:&Self)->Option<Ordering>{Some(self.cmp(other))}}
impl fmt::Display for Decimal{
 fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{
  let n=self.coefficient();if n<0{write!(f,"-")?;}
  let digits=n.unsigned_abs().to_string();let scale=self.scale()as usize;
  if scale==0{return write!(f,"{digits}");}
  if digits.len()>scale{let split=digits.len()-scale;write!(f,"{}.{}",&digits[..split],&digits[split..])}
  else{write!(f,"0.{}{}","0".repeat(scale-digits.len()),digits)}
 }
}

#[cfg(test)]
mod tests{
 use super::*;
 #[test]
 fn canonical_wire_and_extremes(){
  for(s,out)in[("1.000","1"),("-0.000","0"),("00012.34000","12.34"),("+0.0001","0.0001"),("99999999999999999999999999999999999999","99999999999999999999999999999999999999"),("-99999999999999999999999999999999999999","-99999999999999999999999999999999999999"),("0.00000000000000000000000000000000000001","0.00000000000000000000000000000000000001")]{
   let d=Decimal::parse(s).unwrap();assert_eq!(d.to_string(),out);assert_eq!(Decimal::from_bytes(*d.as_bytes()).unwrap(),d);
  }
  for s in [""," 1","1 ","1.2.3","1e3","NaN","Infinity","0.000000000000000000000000000000000000001","100000000000000000000000000000000000000","+","-",".1","1."]{assert!(Decimal::parse(s).is_err(),"{s}");}
  let mut x=[0u8;17];x[16]=1;assert!(Decimal::from_bytes(x).is_err());x[..16].copy_from_slice(&10i128.to_le_bytes());assert!(Decimal::from_bytes(x).is_err());
  x[16]=39;assert!(Decimal::from_bytes(x).is_err());x[16]=0;x[..16].copy_from_slice(&i128::MIN.to_le_bytes());assert!(Decimal::from_bytes(x).is_err());
 }
 #[test]
 fn exact_order_matches_independent_zero_padded_decimal_digit_reference(){
  fn reference(a:Decimal,b:Decimal)->Ordering{
   let sign=a.coefficient().signum().cmp(&b.coefficient().signum());if sign!=Ordering::Equal{return sign;}
   if a.coefficient()==0{return Ordering::Equal;}
   let common=a.scale().max(b.scale())as usize;
   let x=format!("{}{}",a.coefficient().unsigned_abs(),"0".repeat(common-a.scale()as usize));
   let y=format!("{}{}",b.coefficient().unsigned_abs(),"0".repeat(common-b.scale()as usize));
   let ord=x.len().cmp(&y.len()).then_with(||x.cmp(&y));if a.coefficient()<0{ord.reverse()}else{ord}
  }
  let mut seed=0xa123456789abcdefu128;
  for _ in 0..100_000{
   let mut next=||{seed=seed.wrapping_mul(0xda942042e4dd58b5u128).wrapping_add(0x9e3779b97f4a7c15u128);seed};
   let x=next();let y=next();let a=Decimal::new((x%(MAX_COEFFICIENT+1))as i128*if x&1==0{1}else{-1},((x>>18)%39)as u8).unwrap();let b=Decimal::new((y%(MAX_COEFFICIENT+1))as i128*if y&1==0{1}else{-1},((y>>18)%39)as u8).unwrap();
   let order=a.cmp(&b);assert_eq!(order,reference(a,b));assert_eq!(order,b.cmp(&a).reverse());assert_eq!(order==Ordering::Equal,a==b);
  }
  assert!(Decimal::parse("1.0000000000000000000000000000000000001").unwrap()>Decimal::parse("1").unwrap());
  assert!(Decimal::parse("-100").unwrap()<Decimal::parse("-99.999999999999999999999999999999999999").unwrap());
 }
}

/// Fixed bounded exact accumulator: 11 base-10^9 limbs (99 digits).
/// Aligning 38-digit coefficients to scale 38 uses at most 76 digits;
/// summing at most u64::MAX inputs adds at most 20 digits.
const LIMBS:usize=11;
const BASE:u64=1_000_000_000;
#[derive(Clone,Default,PartialEq,Eq)]
struct Magnitude([u32;LIMBS]);
impl Magnitude{
 fn from_u128(mut n:u128)->Self{
  let mut out=Self::default();for x in &mut out.0{*x=(n%(BASE as u128))as u32;n/=BASE as u128;}out
 }
 fn zero(&self)->bool{self.0.iter().all(|x|*x==0)}
 fn cmp(&self,b:&Self)->Ordering{self.0.iter().rev().cmp(b.0.iter().rev())}
 fn mul10(&mut self)->Result<()>{
  let mut carry=0u64;for x in &mut self.0{let n=u64::from(*x)*10+carry;*x=(n%BASE)as u32;carry=n/BASE;}
  if carry!=0{return Err(Error::Invalid("decimal aggregate accumulator overflow"));}Ok(())
 }
 fn add(&mut self,b:&Self)->Result<()>{
  let mut carry=0u64;for(i,x)in self.0.iter_mut().enumerate(){let n=u64::from(*x)+u64::from(b.0[i])+carry;*x=(n%BASE)as u32;carry=n/BASE;}
  if carry!=0{return Err(Error::Invalid("decimal aggregate accumulator overflow"));}Ok(())
 }
 fn sub(&mut self,b:&Self)->Result<()>{
  let mut borrow=0i64;for(i,x)in self.0.iter_mut().enumerate(){let n=i64::from(*x)-i64::from(b.0[i])-borrow;if n<0{*x=(n+BASE as i64)as u32;borrow=1;}else{*x=n as u32;borrow=0;}}
  if borrow!=0{return Err(Error::Corrupt("decimal aggregate subtraction underflow"));}Ok(())
 }
 fn quotient(&self,by:u64)->Result<(Self,u64)>{
  if by==0{return Err(Error::Invalid("decimal aggregate division by zero"));}
  let mut out=Self::default();let mut rem=0u128;
  for i in (0..LIMBS).rev(){let n=rem*(BASE as u128)+u128::from(self.0[i]);out.0[i]=(n/u128::from(by))as u32;rem=n%u128::from(by);}
  Ok((out,rem as u64))
 }
 fn as_u128(&self)->Result<u128>{
  self.0.iter().rev().try_fold(0u128,|n,x|n.checked_mul(BASE as u128).and_then(|v|v.checked_add(u128::from(*x))).ok_or(Error::Invalid("decimal aggregate result precision exceeds 38")))
 }
}
#[derive(Default)]
pub(crate) struct DecimalAccumulator{mag:Magnitude,negative:bool,scale:u8}
impl DecimalAccumulator{
 pub(crate) fn push(&mut self,value:Decimal)->Result<()>{
  let n=value.coefficient();if n==0{return Ok(());}
  let negative=n<0;let mut mag=Magnitude::from_u128(n.unsigned_abs());let scale=value.scale();
  if self.mag.zero(){self.mag=mag;self.negative=negative;self.scale=scale;return Ok(());}
  let common=self.scale.max(scale);
  for _ in self.scale..common{self.mag.mul10()?;}
  for _ in scale..common{mag.mul10()?;}
  self.scale=common;
  if self.negative==negative{self.mag.add(&mag)?;}else{match self.mag.cmp(&mag){
   Ordering::Greater=>self.mag.sub(&mag)?,
   Ordering::Less=>{mag.sub(&self.mag)?;self.mag=mag;self.negative=negative;}
   Ordering::Equal=>{self.mag=Magnitude::default();self.scale=0;self.negative=false;}
  }}
  Ok(())
 }
 fn normal(mut mag:Magnitude,mut scale:u8)->Result<(Magnitude,u8)>{
  if mag.zero(){return Ok((mag,0));}
  while scale>0&&mag.0[0]%10==0{let(q,r)=mag.quotient(10)?;if r!=0{return Err(Error::Corrupt("decimal normalization"));}mag=q;scale-=1;}
  Ok((mag,scale))
 }
 fn result(mag:Magnitude,scale:u8,negative:bool)->Result<Decimal>{
  let(mag,scale)=Self::normal(mag,scale)?;let n=mag.as_u128()?;
  if n>MAX_COEFFICIENT{return Err(Error::Invalid("decimal aggregate result precision exceeds 38"));}
  let n=n as i128;Decimal::new(if negative{-n}else{n},scale)
 }
 pub(crate) fn sum(&self)->Result<Decimal>{Self::result(self.mag.clone(),self.scale,self.negative)}
 pub(crate) fn avg(&self,count:u64)->Result<Decimal>{
  let(mag,mut scale)=Self::normal(self.mag.clone(),self.scale)?;
  let(mut q,mut rem)=mag.quotient(count)?;
  while rem!=0{
   if scale>=38{return Err(Error::Invalid("decimal AVG not exactly representable at scale 38"));}
   let digit=(u128::from(rem)*10)/u128::from(count);
   rem=((u128::from(rem)*10)%u128::from(count))as u64;
   q.mul10()?;q.add(&Magnitude::from_u128(digit))?;scale+=1;
  }
  Self::result(q,scale,self.negative)
 }
}
#[cfg(test)]
mod arithmetic_tests{
 use super::*;
 #[test]
 fn exact_wide_sum_and_terminating_average(){
  let max=Decimal::parse("99999999999999999999999999999999999999").unwrap();
  let mut a=DecimalAccumulator::default();
  a.push(max).unwrap();a.push(max).unwrap();assert!(a.sum().is_err());
  assert_eq!(a.avg(2).unwrap(),max);
  a.push(Decimal::parse("-99999999999999999999999999999999999999").unwrap()).unwrap();
  assert_eq!(a.sum().unwrap(),max);assert!(a.avg(3).is_ok());
  let mut a=DecimalAccumulator::default();a.push(Decimal::parse("0.1").unwrap()).unwrap();a.push(Decimal::parse("0.2").unwrap()).unwrap();
  assert_eq!(a.sum().unwrap(),Decimal::parse("0.3").unwrap());assert_eq!(a.avg(2).unwrap(),Decimal::parse("0.15").unwrap());
  a.push(Decimal::parse("0.2").unwrap()).unwrap();assert!(a.avg(3).is_err());
  let mut a=DecimalAccumulator::default();a.push(max).unwrap();a.push(Decimal::parse("0.00000000000000000000000000000000000001").unwrap()).unwrap();
  a.push(Decimal::parse("-99999999999999999999999999999999999999").unwrap()).unwrap();
  assert_eq!(a.sum().unwrap(),Decimal::parse("0.00000000000000000000000000000000000001").unwrap());
 }
}
