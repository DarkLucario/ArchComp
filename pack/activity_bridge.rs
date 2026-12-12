//! Generate the minimal Android class needed to route activity results into Rust.
//! The only bytecode body is the required super constructor; the callback is native Rust.
use std::{collections::BTreeMap,fs};
use sha1::{Digest,Sha1};
fn u16v(b:&mut Vec<u8>,n:u16){b.extend(n.to_le_bytes());}
fn u32v(b:&mut Vec<u8>,n:u32){b.extend(n.to_le_bytes());}
fn set(b:&mut [u8],p:usize,n:u32){b[p..p+4].copy_from_slice(&n.to_le_bytes());}
fn leb(b:&mut Vec<u8>,mut n:u32){loop{let x=(n&127)as u8;n>>=7;b.push(x|if n>0{128}else{0});if n==0{break;}}}
fn align(b:&mut Vec<u8>){while b.len()%4!=0{b.push(0);}}
fn main(){
 let output=std::env::args().nth(1).unwrap_or("pack/classes.dex".into());
 let class="Lorg/archcomp/archbox/ArchBoxActivity;";
 let parent="Landroid/app/NativeActivity;";
 let handler="Ljava/lang/reflect/InvocationHandler;";let object="Ljava/lang/Object;";let reflect="Ljava/lang/reflect/Method;";let array="[Ljava/lang/Object;";
 let mut strings=vec![handler,object,reflect,array,"LLLL","invoke","<init>","I","Landroid/content/Intent;",parent,class,"RustActivityBridge","V","VIIL","onActivityResult"];strings.sort();strings.dedup();
 let si:BTreeMap<_,_>=strings.iter().enumerate().map(|(i,s)|(*s,i as u32)).collect();
 let mut types=vec![handler,object,reflect,array,"I","Landroid/content/Intent;",parent,class,"V"];types.sort_by_key(|s|si[s]);
 let ti:BTreeMap<_,_>=types.iter().enumerate().map(|(i,s)|(*s,i as u32)).collect();
 let mut protos=vec![("V","V",vec![]),("VIIL","V",vec![ti["I"],ti["I"],ti["Landroid/content/Intent;"]]),("LLLL",object,vec![ti[object],ti[reflect],ti[array]])];protos.sort_by_key(|p|(ti[p.1],p.2.clone()));
 let proto=|name:&str|protos.iter().position(|p|p.0==name).unwrap()as u16;
 let mut methods=vec![(ti[parent],si["<init>"],proto("V")),(ti[class],si["<init>"],proto("V")),(ti[class],si["onActivityResult"],proto("VIIL")),(ti[class],si["invoke"],proto("LLLL"))];methods.sort();
 let mi=|name:&str,owner:&str|methods.iter().position(|m|m.0==ti[owner]&&m.1==si[name]).unwrap() as u32;
 let so=112;let to=so+strings.len()*4;let po=to+types.len()*4;let mo=po+protos.len()*12;let co=mo+methods.len()*8;let data=co+32;
 let mut b=vec![0u8;data];let mut maps=vec![(0u16,1u32,0u32),(1,strings.len()as u32,so as u32),(2,types.len()as u32,to as u32),(3,protos.len()as u32,po as u32),(5,methods.len()as u32,mo as u32),(6,1,co as u32)];
 let mut params=vec![];
 let firstlist=b.len()as u32;let mut lists=0;
 for (_,_,p) in &protos {if p.is_empty(){params.push(0);}else{align(&mut b);let at=b.len()as u32;params.push(at);lists+=1;u32v(&mut b,p.len()as u32);for t in p{u16v(&mut b,*t as u16);}align(&mut b);}}
 align(&mut b);let interfaces=b.len()as u32;u32v(&mut b,1);u16v(&mut b,ti[handler]as u16);align(&mut b);lists+=1;maps.push((0x1001,lists,firstlist));
 align(&mut b);let code=b.len()as u32;maps.push((0x2001,1,code));
 for n in [1u16,1,1,0]{u16v(&mut b,n);}u32v(&mut b,0);u32v(&mut b,4);for n in [0x1070,mi("<init>",parent)as u16,0,0x000e]{u16v(&mut b,n);}
 let classdata=b.len()as u32;maps.push((0x2000,1,classdata));for n in [0,0,1,2]{leb(&mut b,n);}leb(&mut b,mi("<init>",class));leb(&mut b,0x10001);leb(&mut b,code);
 let mut callbacks=vec![(mi("onActivityResult",class),0x104),(mi("invoke",class),0x101)];callbacks.sort();let mut previous=0;for (index,flags)in callbacks{leb(&mut b,index-previous);leb(&mut b,flags);leb(&mut b,0);previous=index;}
 let firststring=b.len()as u32;maps.push((0x2002,strings.len()as u32,firststring));
 for(i,s)in strings.iter().enumerate(){let at=b.len()as u32;set(&mut b,so+i*4,at);leb(&mut b,s.encode_utf16().count()as u32);b.extend(s.as_bytes());b.push(0);}
 align(&mut b);let map=b.len()as u32;maps.push((0x1000,1,map));maps.sort_by_key(|m|m.2);u32v(&mut b,maps.len()as u32);for(t,n,at)in maps{u16v(&mut b,t);u16v(&mut b,0);u32v(&mut b,n);u32v(&mut b,at);}
 for(i,t)in types.iter().enumerate(){set(&mut b,to+i*4,si[t]);}
 for(i,(short,ret,_))in protos.iter().enumerate(){set(&mut b,po+i*12,si[short]);set(&mut b,po+i*12+4,ti[ret]);set(&mut b,po+i*12+8,params[i]);}
 for(i,(class,name,proto))in methods.iter().enumerate(){let at=mo+i*8;b[at..at+2].copy_from_slice(&(*class as u16).to_le_bytes());b[at+2..at+4].copy_from_slice(&proto.to_le_bytes());set(&mut b,at+4,*name);}
 for(i,n)in [ti[class],1,ti[parent],interfaces,si["RustActivityBridge"],0,classdata,0].into_iter().enumerate(){set(&mut b,co+i*4,n);}
 b[..8].copy_from_slice(b"dex\n035\0");let len=b.len()as u32;
 for(p,n)in [(32,len),(36,112),(40,0x12345678),(52,map),(56,strings.len()as u32),(60,so as u32),(64,types.len()as u32),(68,to as u32),(72,protos.len()as u32),(76,po as u32),(88,methods.len()as u32),(92,mo as u32),(96,1),(100,co as u32),(104,len-data as u32),(108,data as u32)]{set(&mut b,p,n);}
 let digest=Sha1::digest(&b[32..]);b[12..32].copy_from_slice(&digest);let checksum=adler2::adler32_slice(&b[12..]);set(&mut b,8,checksum);fs::write(output,b).unwrap();
}
