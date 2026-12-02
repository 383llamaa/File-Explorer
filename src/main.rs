
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod filesystem;
mod transfer;

use crossbeam_channel::Receiver;
use filesystem::{Entry, ScanMessage};
use std::{
    ffi::{c_void, OsStr},
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Controls::{
            InitCommonControlsEx, LVCOLUMNW, LVITEMW, NMHDR,
            INITCOMMONCONTROLSEX, ICC_LISTVIEW_CLASSES, LVCF_TEXT, LVCF_WIDTH,
            LVIF_TEXT, LVNI_SELECTED, LVM_DELETEALLITEMS, LVM_GETNEXTITEM,
            LVM_INSERTCOLUMNW, LVM_INSERTITEMW, LVM_SETEXTENDEDLISTVIEWSTYLE,
            LVM_SETITEMTEXTW, LVS_EX_DOUBLEBUFFER, LVS_EX_FULLROWSELECT,
            LVS_REPORT, LVS_SHOWSELALWAYS, NM_DBLCLK,
        },
        WindowsAndMessaging::{
            AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
            DestroyMenu, DispatchMessageW, GetMessageW, GetWindowTextLengthW,
            LoadCursorW, LoadIconW, MessageBoxW, MoveWindow, PostQuitMessage, KillTimer,
            RegisterClassW, SendMessageW, SetTimer, ShowWindow, TrackPopupMenu, SetForegroundWindow,
            TranslateMessage, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT,
            ES_AUTOHSCROLL, IDC_ARROW, MB_ICONERROR, MB_OK,
            MF_STRING, MSG, SW_SHOW, TPM_RETURNCMD, WM_COMMAND, WM_CONTEXTMENU,
            WM_CREATE, WM_DESTROY, WM_NOTIFY, WM_SIZE, WM_TIMER, WM_CLOSE, WNDCLASSW,
            WS_CHILD, WS_CLIPCHILDREN, WS_EX_CLIENTEDGE, WS_OVERLAPPEDWINDOW,
            WS_TABSTOP, WS_VISIBLE,
        },
    },
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowTextW as GetText, SetWindowTextW};


type HMENU = *mut c_void;

#[link(name = "user32")]
extern "system" {
    fn SetFocus(hwnd: HWND) -> HWND;
    fn EnableWindow(hwnd: HWND, enable: i32) -> i32;
    fn UpdateWindow(hwnd: HWND) -> i32;
    fn DestroyWindow(hwnd: HWND) -> i32;
}

const ID_BACK:u16=101; const ID_FORWARD:u16=102; const ID_UP:u16=103; const ID_REFRESH:u16=104;
const ID_GO:u16=105; const ID_NEW_FOLDER:u16=106; const ID_COPY:u16=107; const ID_CUT:u16=108;
const ID_PASTE:u16=109; const ID_RENAME:u16=110; const ID_DELETE:u16=111; const ID_PROPERTIES:u16=112;
const ID_TERMINAL:u16=113; const ID_SEARCH:u16=114;
const ID_NAV_HOME:u16=201; const ID_NAV_DESKTOP:u16=202; const ID_NAV_DOWNLOADS:u16=203;
const ID_NAV_DOCUMENTS:u16=204; const ID_NAV_PICTURES:u16=205; const ID_NAV_THISPC:u16=206;
const ID_CTX_OPEN:u16=301; const ID_CTX_COPY:u16=302; const ID_CTX_CUT:u16=303;
const ID_CTX_RENAME:u16=304; const ID_CTX_DELETE:u16=305; const ID_CTX_PROPERTIES:u16=306;
const TIMER_ID:usize=1;
const ID_BREADCRUMB_BASE:u16=500;
const ID_DRIVE_C:u16=220; const ID_DRIVE_D:u16=221;

fn wide(s:&str)->Vec<u16>{ OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect() }
fn loword(v:usize)->u16 { (v & 0xffff) as u16 }
fn home_dir()->PathBuf { std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(||PathBuf::from("C:\\")) }

struct Controls { address:HWND, search:HWND, list:HWND, status:HWND, sidebar:Vec<HWND>, toolbar:Vec<HWND>, breadcrumbs:Vec<HWND>, inspector:Vec<HWND>, sections:Vec<HWND> }
struct State {
    hwnd:HWND, controls:Option<Controls>, path:PathBuf, back:Vec<PathBuf>, forward:Vec<PathBuf>,
    entries:Vec<Entry>, selected:Option<PathBuf>, scan:Option<Receiver<ScanMessage>>,
    clipboard:Vec<PathBuf>, cut:bool, transfer:Option<transfer::TransferTask>,
    transfer_text:String, search_text:String, sort:u8, status_text:String, breadcrumb_paths:Vec<PathBuf>,
}
static mut STATE:Option<State>=None;

impl State {
    fn new(hwnd:HWND)->Self {
        let p=home_dir();
        Self{hwnd,controls:None,path:p,back:vec![],forward:vec![],entries:vec![],selected:None,
            scan:None,clipboard:vec![],cut:false,transfer:None,transfer_text:String::new(),
            search_text:String::new(),sort:0,status_text:"Ready".into(),breadcrumb_paths:Vec::new()}
    }
    fn refresh(&mut self) {
        let (tx,rx)=crossbeam_channel::unbounded();
        self.entries.clear(); self.scan=Some(rx);
        filesystem::scan_async(self.path.clone(),tx);
        self.status_text="Loading folder…".into();
    }
    fn navigate(&mut self,p:PathBuf,remember:bool) {
        if p.is_dir() {
            if remember && p!=self.path { self.back.push(self.path.clone()); self.forward.clear(); }
            self.path=p; self.selected=None; self.update_breadcrumbs(); self.refresh();
            if let Some(c)=&self.controls { unsafe { SetWindowTextW(c.address,wide(&self.path.display().to_string()).as_ptr()); } }
        } else { self.status_text="This location is not a folder".into(); }
    }
    fn selected_index(&self)->Option<usize> { self.selected.as_ref().and_then(|p|self.entries.iter().position(|e|&e.path==p)) }
    fn update_breadcrumbs(&mut self) {
        let Some(c)=&self.controls else{return};
        let mut parts:Vec<PathBuf>=self.path.ancestors().map(Path::to_path_buf).collect();
        parts.reverse(); self.breadcrumb_paths=parts.clone();
        unsafe { for (i,h) in c.breadcrumbs.iter().enumerate() {
            if let Some(path)=parts.get(i) {
                let label=path.file_name().map(|n|n.to_string_lossy().into_owned()).unwrap_or_else(||path.display().to_string());
                SetWindowTextW(*h,wide(&format!("{}  ›",label)).as_ptr()); ShowWindow(*h,SW_SHOW);
            } else { ShowWindow(*h,0); }
        }}
    }
    fn populate(&mut self) {
        let Some(c)=&self.controls else{return};
        unsafe {
            SendMessageW(c.list,LVM_DELETEALLITEMS,0,0);
            let filter=self.search_text.to_lowercase();
            let mut rows:Vec<Entry>=self.entries.iter().filter(|e|filter.is_empty()||e.name.to_lowercase().contains(&filter)).cloned().collect();
            rows.sort_by(|a,b| b.is_dir.cmp(&a.is_dir).then_with(||match self.sort {
                1=>b.size.cmp(&a.size),
                2=>b.modified.cmp(&a.modified),
                3=>a.path.extension().unwrap_or_default().to_string_lossy().to_lowercase().cmp(&b.path.extension().unwrap_or_default().to_string_lossy().to_lowercase()),
                _=>a.name.to_lowercase().cmp(&b.name.to_lowercase())
            }));
            for (i,e) in rows.iter().enumerate() {
                let display=if e.is_dir {format!("📁  {}",e.name)} else {format!("📄  {}",e.name)};
                let mut name=wide(&display);
                let mut item:LVITEMW=std::mem::zeroed();
                item.mask=LVIF_TEXT; item.iItem=i as i32; item.pszText=name.as_mut_ptr();
                SendMessageW(c.list,LVM_INSERTITEMW,0,&item as *const _ as isize);
                let modified=e.modified.map(format_time).unwrap_or_default();
                let kind=if e.is_dir {"File folder".to_string()} else {e.path.extension().map(|x|format!("{} File",x.to_string_lossy().to_uppercase())).unwrap_or_else(||"File".into())};
                let size=if e.is_dir {String::new()} else {filesystem::format_size(e.size)};
                for (col,text) in [(1,modified),(2,kind),(3,size)] {
                    let mut textw=wide(&text); let mut sub:LVITEMW=std::mem::zeroed();
                    sub.iSubItem=col; sub.pszText=textw.as_mut_ptr();
                    SendMessageW(c.list,LVM_SETITEMTEXTW,i,&sub as *const _ as isize);
                }
            }
            let total=rows.iter().filter(|e|!e.is_dir).map(|e|e.size).sum::<u64>();
            let mut selected_count=0usize; let mut cursor=usize::MAX;
            loop { let next=SendMessageW(c.list,LVM_GETNEXTITEM,cursor,LVNI_SELECTED as isize); if next<0 {break;} selected_count+=1; cursor=next as usize; if selected_count>rows.len(){break;} }
            let status=if self.scan.is_some() {"Loading folder contents…".to_string()} else {format!("{} items  ·  {} selected  ·  {} total  {}",rows.len(),selected_count,filesystem::format_size(total),self.transfer_text)};
            SetWindowTextW(c.status,wide(&status).as_ptr());
        }
    }
    fn poll(&mut self) {
        let mut finished=false;
        if let Some(rx)=&self.scan {
            while let Ok(m)=rx.try_recv() {
                match m { ScanMessage::Entry(e)=>self.entries.push(e), ScanMessage::Finished(r)=>{if let Err(e)=r{self.status_text=e;} finished=true;break;} }
            }
        }
        if finished {self.scan=None;self.populate();}
        let mut transfer_done=false;
        if let Some(t)=&self.transfer {
            while let Ok(e)=t.rx.try_recv() {
                match e {
                    transfer::TransferEvent::Started{total}=>self.transfer_text=format!("Transferring {total} item(s)"),
                    transfer::TransferEvent::Progress{current,total,bytes,speed,current_name}=>{
                        self.transfer_text=format!("{current}/{total}  {current_name}  {} copied · {}/s",filesystem::format_size(bytes),filesystem::format_size(speed as u64));
                    }
                    transfer::TransferEvent::Finished{copied,errors,cancelled}=>{
                        self.transfer_text=format!("{copied} completed{}",if cancelled{" · cancelled"}else{""});
                        if !errors.is_empty(){self.status_text=errors.join(" | ");}
                        transfer_done=true;
                    }
                }
            }
        }
        if transfer_done {self.transfer=None;self.refresh();}
    }
    fn selected_path(&self)->Option<PathBuf>{self.selected.clone()}
    fn copy_or_cut(&mut self,cut:bool){if let Some(p)=self.selected_path(){self.clipboard=vec![p];self.cut=cut;self.status_text=if cut{"Cut — ready to move"}else{"Copied — ready to paste"}.into();}}
    fn paste(&mut self){
        if self.clipboard.is_empty()||self.transfer.is_some(){return;}
        self.transfer=Some(transfer::start_copy(self.clipboard.clone(),self.path.clone(),self.cut));
        self.transfer_text="Starting transfer…".into();
    }
}

fn format_time(t:SystemTime)->String{
    let secs=t.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    // Windows-friendly compact timestamp; conversion to local time is intentionally left to Explorer's shell UI.
    format!("Unix {secs}")
}
unsafe fn create_child(parent:HWND,class:&str,text:&str,style:u32,ex:u32,id:u16)->HWND{
    CreateWindowExW(ex,wide(class).as_ptr(),wide(text).as_ptr(),style|WS_CHILD|WS_VISIBLE|WS_TABSTOP,
        0,0,100,26,parent,id as usize as HMENU,GetModuleHandleW(null()),null())
}
unsafe fn create_controls(hwnd:HWND)->Controls{
    let address=CreateWindowExW(WS_EX_CLIENTEDGE,wide("EDIT").as_ptr(),wide("").as_ptr(),WS_CHILD|WS_VISIBLE|WS_TABSTOP|(ES_AUTOHSCROLL as u32),250,10,520,32,hwnd,900usize as HMENU,GetModuleHandleW(null()),null());
    let search=CreateWindowExW(WS_EX_CLIENTEDGE,wide("EDIT").as_ptr(),wide("").as_ptr(),WS_CHILD|WS_VISIBLE|WS_TABSTOP|(ES_AUTOHSCROLL as u32),800,10,300,32,hwnd,ID_SEARCH as usize as HMENU,GetModuleHandleW(null()),null());
    let mut toolbar=Vec::new();
    for (id,label) in [(ID_BACK,"←"),(ID_FORWARD,"→"),(ID_UP,"↑"),(ID_REFRESH,"↻"),(ID_GO,"Go"),(ID_NEW_FOLDER,"+ New folder"),(ID_COPY,"Copy"),(ID_CUT,"Cut"),(ID_PASTE,"Paste"),(ID_RENAME,"Rename"),(ID_DELETE,"Delete"),(ID_PROPERTIES,"Details"),(ID_TERMINAL,"Terminal")] { toolbar.push(create_child(hwnd,"BUTTON",label,WS_TABSTOP,0,id)); }
    let mut sidebar=Vec::new();
    for (id,label) in [(ID_NAV_HOME,"⌂  Home"),(ID_NAV_DESKTOP,"▣  Desktop"),(ID_NAV_DOWNLOADS,"↓  Downloads"),(ID_NAV_DOCUMENTS,"▤  Documents"),(ID_NAV_PICTURES,"▧  Pictures"),(ID_NAV_THISPC,"▣  This PC"),(ID_DRIVE_C,"▰  Local Disk (C:)"),(ID_DRIVE_D,"▰  Local Disk (D:)"),(230,"☁  OneDrive · not connected"),(231,"☁  Dropbox · not connected"),(232,"☁  Google Drive · not connected"),(233,"●  Red tag · coming soon"),(234,"●  Green tag · coming soon"),(235,"●  Blue tag · coming soon")] { sidebar.push(create_child(hwnd,"BUTTON",label,WS_TABSTOP,0,id)); }
    let sections=vec![create_child(hwnd,"STATIC","QUICK ACCESS",0,0,940),create_child(hwnd,"STATIC","DRIVES",0,0,941),create_child(hwnd,"STATIC","CLOUD STORAGE",0,0,942),create_child(hwnd,"STATIC","TAGS",0,0,943),create_child(hwnd,"STATIC","FILE INSPECTOR",0,0,944),create_child(hwnd,"STATIC","PREVIEW",0,0,945),create_child(hwnd,"STATIC","PROPERTIES",0,0,946),create_child(hwnd,"STATIC","VIEW OPTIONS",0,0,947)];
    let mut breadcrumbs=Vec::new(); for i in 0..8 {breadcrumbs.push(create_child(hwnd,"BUTTON","",WS_TABSTOP,0,ID_BREADCRUMB_BASE+i as u16));}
    let list=CreateWindowExW(WS_EX_CLIENTEDGE,wide("SysListView32").as_ptr(),wide("").as_ptr(),WS_CHILD|WS_VISIBLE|WS_TABSTOP|LVS_REPORT|LVS_SHOWSELALWAYS,220,120,780,600,hwnd,901usize as HMENU,GetModuleHandleW(null()),null());
    SendMessageW(list,LVM_SETEXTENDEDLISTVIEWSTYLE,0,(LVS_EX_FULLROWSELECT|LVS_EX_DOUBLEBUFFER) as isize);
    for (i,(title,width)) in [("Name",360),("Date modified",180),("Type",130),("Size",100)].iter().enumerate(){let mut t=wide(title);let mut col:LVCOLUMNW=std::mem::zeroed();col.mask=LVCF_TEXT|LVCF_WIDTH;col.cx=*width;col.pszText=t.as_mut_ptr();SendMessageW(list,LVM_INSERTCOLUMNW,i,&col as *const _ as isize);}
    let mut inspector=Vec::new();
    for (id,label) in [(950,"Select a file to inspect"),(951,"No preview available"),(952,"Name: —"),(953,"Type: —"),(954,"Modified: —"),(955,"Size: —"),(956,"Location: —"),(957,"Font size: 100%"),(958,"Layout: Details"),(959,"Extensions: Manage")] {inspector.push(create_child(hwnd,"STATIC",label,0,0,id));}
    let status=create_child(hwnd,"STATIC","Ready",0,0,902);
    Controls{address,search,list,status,sidebar,toolbar,breadcrumbs,inspector,sections}
}
unsafe fn layout(c:&Controls,hwnd:HWND){
    let mut r:windows_sys::Win32::Foundation::RECT=std::mem::zeroed();windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd,&mut r);
    let w=r.right-r.left;let h=r.bottom-r.top;
    MoveWindow(c.address,250,10,(w-650).max(220),32,1);MoveWindow(c.search,(w-370).max(520),10,350,32,1);
    let widths=[38,38,38,42,48,102,58,48,58,70,68,74,72];let mut x=12;
    for (i,b) in c.toolbar.iter().enumerate(){let ww=*widths.get(i).unwrap_or(&68);MoveWindow(*b,x,52,ww,30,1);x+=ww+5;}
    for (idx,y) in [(0,98),(1,292),(2,390),(3,502)] {if let Some(label)=c.sections.get(idx){MoveWindow(*label,16,y,205,20,1);}}
    let side_y=[120,154,188,222,256,290,314,348,412,446,480,524,558,592];
    for (i,b) in c.sidebar.iter().enumerate(){MoveWindow(*b,10,*side_y.get(i).unwrap_or(&620),202,30,1);}
    let mut cx=230;for (i,b) in c.breadcrumbs.iter().enumerate(){let ww=if i==0{88}else{108};MoveWindow(*b,cx,92,ww,28,1);cx+=ww+2;}
    let left=222;let inspector_w=270;let main_w=(w-left-inspector_w-22).max(280);MoveWindow(c.list,left,130,main_w,(h-174).max(160),1);
    let ix=left+main_w+12;
    for (idx,y) in [(4,98),(5,128),(6,270),(7,350)] {if let Some(label)=c.sections.get(idx){MoveWindow(*label,ix,y,inspector_w-12,20,1);}}
    let ys=[112,144,278,310,342,374,406,386,420,454];
    for (i,control) in c.inspector.iter().enumerate(){MoveWindow(*control,ix,ys[i],inspector_w-12,if i==1{116}else{26},1);}
    MoveWindow(c.status,10,h-30,w-20,22,1);
}
fn folder_for(id:u16)->PathBuf{
    let home=home_dir();
    match id {
        ID_NAV_DESKTOP=>home.join("Desktop"),ID_NAV_DOWNLOADS=>home.join("Downloads"),
        ID_NAV_DOCUMENTS=>home.join("Documents"),ID_NAV_PICTURES=>home.join("Pictures"),
        ID_NAV_THISPC=>PathBuf::from("C:\\"),_=>home
    }
}
unsafe fn selected_from_list(s:&mut State)->Option<PathBuf>{
    let c=s.controls.as_ref()?;
    let index=SendMessageW(c.list,LVM_GETNEXTITEM,usize::MAX,LVNI_SELECTED as isize);
    if index<0{return None;}
    let filter=s.search_text.to_lowercase();
    let mut rows:Vec<Entry>=s.entries.iter().filter(|e|filter.is_empty()||e.name.to_lowercase().contains(&filter)).cloned().collect();
    rows.sort_by(|a,b|b.is_dir.cmp(&a.is_dir).then_with(||match s.sort{1=>b.size.cmp(&a.size),2=>b.modified.cmp(&a.modified),3=>a.path.extension().unwrap_or_default().cmp(b.path.extension().unwrap_or_default()),_=>a.name.to_lowercase().cmp(&b.name.to_lowercase())}));
    rows.get(index as usize).map(|e|e.path.clone())
}
unsafe fn update_inspector(s:&State){
    let Some(c)=&s.controls else{return};let Some(path)=s.selected.as_ref() else{for (i,t) in ["Select a file to inspect","No preview available","Name: —","Type: —","Modified: —","Size: —","Location: —"].iter().enumerate(){if let Some(h)=c.inspector.get(i){SetWindowTextW(*h,wide(t).as_ptr());}}return;};
    let meta=std::fs::metadata(path).ok();let name=path.file_name().unwrap_or_default().to_string_lossy();
    let kind=if path.is_dir(){"Folder".to_string()}else{path.extension().map(|x|format!("{} file",x.to_string_lossy().to_uppercase())).unwrap_or_else(||"File".into())};
    let modified=meta.as_ref().and_then(|m|m.modified().ok()).map(format_time).unwrap_or_else(||"Unavailable".into());
    let size=if path.is_dir(){"—".into()}else{meta.as_ref().map(|m|filesystem::format_size(m.len())).unwrap_or_else(||"Unavailable".into())};
    let values=[name.to_string(),if path.is_dir(){"Folder preview".into()}else{"File preview".into()},format!("Name: {}",name),format!("Type: {}",kind),format!("Modified: {}",modified),format!("Size: {}",size),format!("Location: {}",path.parent().unwrap_or(path).display())];
    for (i,t) in values.iter().enumerate(){if let Some(h)=c.inspector.get(i){SetWindowTextW(*h,wide(t).as_ptr());}}
}

unsafe fn show_properties(hwnd:HWND,p:&Path){
    let m=std::fs::metadata(p).ok();
    let text=format!("Name: {}\nLocation: {}\nType: {}\nSize: {}\nRead-only: {}",
        p.file_name().unwrap_or_default().to_string_lossy(),p.parent().unwrap_or(p).display(),
        if p.is_dir(){"Folder"}else{"File"},m.as_ref().map(|x|filesystem::format_size(x.len())).unwrap_or_else(||"Unavailable".into()),
        m.as_ref().map(|x|x.permissions().readonly()).unwrap_or(false));
    MessageBoxW(hwnd,wide(&text).as_ptr(),wide("Lumen Properties").as_ptr(),MB_OK);
}
unsafe fn open_item(s:&mut State){
    if let Some(p)=s.selected_path(){if p.is_dir(){s.navigate(p,true);}else{let _=std::process::Command::new("explorer").arg(p).spawn();}}
}

static mut PROMPT_EDIT:HWND=null_mut();
static mut PROMPT_INITIAL:String=String::new();
static mut PROMPT_RESULT:Option<String>=None;
static mut PROMPT_DONE:bool=false;

unsafe extern "system" fn prompt_proc(hwnd:HWND,msg:u32,w:WPARAM,l:LPARAM)->LRESULT{
    match msg{
        WM_CREATE=>{
            CreateWindowExW(0,wide("STATIC").as_ptr(),wide("Enter a name:").as_ptr(),WS_CHILD|WS_VISIBLE,
                16,14,340,22,hwnd,null_mut(),GetModuleHandleW(null()),null());
            PROMPT_EDIT=CreateWindowExW(WS_EX_CLIENTEDGE,wide("EDIT").as_ptr(),wide("").as_ptr(),
                WS_CHILD|WS_VISIBLE|WS_TABSTOP|(ES_AUTOHSCROLL as u32),16,42,340,28,hwnd,1001usize as HMENU,GetModuleHandleW(null()),null());
            SetWindowTextW(PROMPT_EDIT,wide(&PROMPT_INITIAL).as_ptr());
            CreateWindowExW(0,wide("BUTTON").as_ptr(),wide("OK").as_ptr(),WS_CHILD|WS_VISIBLE|WS_TABSTOP,
                190,84,78,28,hwnd,1usize as HMENU,GetModuleHandleW(null()),null());
            CreateWindowExW(0,wide("BUTTON").as_ptr(),wide("Cancel").as_ptr(),WS_CHILD|WS_VISIBLE|WS_TABSTOP,
                278,84,78,28,hwnd,2usize as HMENU,GetModuleHandleW(null()),null());
            SetFocus(PROMPT_EDIT);0
        }
        WM_COMMAND=>{
            match loword(w){
                1=>{let n=GetWindowTextLengthW(PROMPT_EDIT) as usize;let mut b=vec![0u16;n+1];GetText(PROMPT_EDIT,b.as_mut_ptr(),b.len() as i32);PROMPT_RESULT=Some(String::from_utf16_lossy(&b[..n]));DestroyWindow(hwnd);}
                2=>{DestroyWindow(hwnd);},
                _=>{}
            }0
        }
        WM_CLOSE=>{DestroyWindow(hwnd);0}
        WM_DESTROY=>{PROMPT_DONE=true;0}
        _=>DefWindowProcW(hwnd,msg,w,l)
    }
}
unsafe fn prompt_input(parent:HWND,title:&str,initial:&str)->Option<String>{
    KillTimer(parent,TIMER_ID);
    PROMPT_INITIAL=initial.to_string();PROMPT_RESULT=None;PROMPT_DONE=false;
    let instance=GetModuleHandleW(null());let class=wide("LumenPromptWindow");
    let wc=WNDCLASSW{style:CS_HREDRAW|CS_VREDRAW,lpfnWndProc:Some(prompt_proc),hInstance:instance,
        hIcon:LoadIconW(instance,1 as *const u16),hCursor:LoadCursorW(null_mut(),IDC_ARROW),
        hbrBackground:(windows_sys::Win32::Graphics::Gdi::COLOR_WINDOW+1) as _,
        lpszMenuName:null(),lpszClassName:class.as_ptr(),cbClsExtra:0,cbWndExtra:0};
    RegisterClassW(&wc);
    EnableWindow(parent,0);
    let win=CreateWindowExW(0x00000001,class.as_ptr(),wide(title).as_ptr(),
        0x00C00000|0x80000000|WS_VISIBLE, CW_USEDEFAULT,CW_USEDEFAULT,390,165,
        parent,null_mut(),instance,null());
    if win.is_null(){EnableWindow(parent,1);SetTimer(parent,TIMER_ID,80,None);return None;}
    let mut msg:MSG=std::mem::zeroed();
    while !PROMPT_DONE && GetMessageW(&mut msg,null_mut(),0,0)>0{
        TranslateMessage(&msg);DispatchMessageW(&msg);
    }
    EnableWindow(parent,1);SetForegroundWindow(parent);SetTimer(parent,TIMER_ID,80,None);
    PROMPT_RESULT.take().filter(|x|!x.trim().is_empty())
}

unsafe extern "system" fn wndproc(hwnd:HWND,msg:u32,w:WPARAM,l:LPARAM)->LRESULT{
    match msg {
        WM_CREATE=>{
            let mut icc=INITCOMMONCONTROLSEX{dwSize:std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,dwICC:ICC_LISTVIEW_CLASSES};
            InitCommonControlsEx(&mut icc);
            let mut s=State::new(hwnd);s.controls=Some(create_controls(hwnd));s.refresh();
            STATE=Some(s);if let Some(st)=STATE.as_mut(){st.update_breadcrumbs();}SetTimer(hwnd,TIMER_ID,80,None);0
        }
        WM_SIZE=>{if let Some(s)=STATE.as_ref(){if let Some(c)=&s.controls{layout(c,hwnd);}}0}
        WM_TIMER=>{if let Some(s)=STATE.as_mut(){s.poll();}0}
        WM_NOTIFY=>{
            let hdr=&*(l as *const NMHDR);
            if hdr.code==NM_DBLCLK{
                if let Some(s)=STATE.as_mut(){let picked=selected_from_list(s);s.selected=picked;open_item(s);}
            } else if hdr.code==(-2i32 as u32) {
                if let Some(s)=STATE.as_mut(){s.selected=selected_from_list(s);update_inspector(s);s.populate();}
            }
            0
        }
        WM_CONTEXTMENU=>{
            if let Some(s)=STATE.as_mut(){
                let picked=selected_from_list(s);s.selected=picked;
                if s.selected.is_some(){
                    let menu=CreatePopupMenu();
                    AppendMenuW(menu,MF_STRING,ID_CTX_OPEN as usize,wide("Open").as_ptr());
                    AppendMenuW(menu,MF_STRING,ID_CTX_COPY as usize,wide("Copy").as_ptr());
                    AppendMenuW(menu,MF_STRING,ID_CTX_CUT as usize,wide("Cut").as_ptr());
                    AppendMenuW(menu,MF_STRING,ID_CTX_RENAME as usize,wide("Rename").as_ptr());
                    AppendMenuW(menu,MF_STRING,ID_CTX_DELETE as usize,wide("Move to Recycle Bin").as_ptr());
                    AppendMenuW(menu,MF_STRING,ID_CTX_PROPERTIES as usize,wide("Properties").as_ptr());
                    let x=(l as u32 as u16) as i32; let y=((l as u32>>16) as u16) as i32;
                    let cmd=TrackPopupMenu(menu,TPM_RETURNCMD,x,y,0,hwnd,null());
                    DestroyMenu(menu);
                    if cmd!=0{SendMessageW(hwnd,WM_COMMAND,cmd as usize,0);}
                }
            }0
        }
        WM_COMMAND=>{
            let id=loword(w);
            if let Some(s)=STATE.as_mut(){
                let picked=selected_from_list(s);s.selected=picked;
                match id {
                    ID_BACK=>if let Some(p)=s.back.pop(){s.forward.push(s.path.clone());s.navigate(p,false);},
                    ID_FORWARD=>if let Some(p)=s.forward.pop(){s.back.push(s.path.clone());s.navigate(p,false);},
                    ID_UP=>if let Some(p)=s.path.parent(){s.navigate(p.to_path_buf(),true);},
                    ID_REFRESH=>s.refresh(),
                    ID_GO=>{if let Some(c)=&s.controls{let n=GetWindowTextLengthW(c.address) as usize;let mut b=vec![0u16;n+1];GetText(c.address,b.as_mut_ptr(),b.len() as i32);let p=String::from_utf16_lossy(&b[..n]);s.navigate(PathBuf::from(p),true);}},
                    ID_SEARCH=>{if let Some(c)=&s.controls{let n=GetWindowTextLengthW(c.search) as usize;let mut b=vec![0u16;n+1];GetText(c.search,b.as_mut_ptr(),b.len() as i32);s.search_text=String::from_utf16_lossy(&b[..n]);s.populate();}},
                    ID_NEW_FOLDER=>if let Some(name)=prompt_input(hwnd,"Create new folder","New folder"){
                        match filesystem::create_folder(&s.path,&name){Ok(_)=>s.refresh(),Err(e)=>s.status_text=format!("Create folder failed: {e}")}
                    },
                    ID_COPY|ID_CTX_COPY=>s.copy_or_cut(false),ID_CUT|ID_CTX_CUT=>s.copy_or_cut(true),
                    ID_PASTE=>s.paste(),
                    ID_DELETE|ID_CTX_DELETE=>if let Some(p)=s.selected_path(){match trash::delete(&p){Ok(_)=>{s.selected=None;s.refresh();},Err(e)=>s.status_text=format!("Delete failed: {e}")}},
                    ID_PROPERTIES|ID_CTX_PROPERTIES=>if let Some(p)=s.selected_path(){show_properties(hwnd,&p);},
                    ID_TERMINAL=>{let _=std::process::Command::new("cmd").args(["/K",&format!("cd /d \"{}\"",s.path.display())]).current_dir(&s.path).spawn();},
                    ID_RENAME|ID_CTX_RENAME=>if let Some(old)=s.selected_path(){
                        let initial=old.file_name().unwrap_or_default().to_string_lossy().to_string();
                        if let Some(new_name)=prompt_input(hwnd,"Rename item",&initial){
                            match filesystem::rename(&old,&new_name){Ok(new_path)=>{s.selected=Some(new_path);s.refresh();},Err(e)=>s.status_text=format!("Rename failed: {e}")}
                        }
                    },
                    ID_CTX_OPEN=>open_item(s),
                    ID_NAV_HOME|ID_NAV_DESKTOP|ID_NAV_DOWNLOADS|ID_NAV_DOCUMENTS|ID_NAV_PICTURES|ID_NAV_THISPC=>s.navigate(folder_for(id),true),
                    ID_DRIVE_C=>s.navigate(PathBuf::from("C:\\"),true),
                    ID_DRIVE_D=>s.navigate(PathBuf::from("D:\\"),true),
                    id if id>=ID_BREADCRUMB_BASE && id<ID_BREADCRUMB_BASE+8=>{let i=(id-ID_BREADCRUMB_BASE) as usize;if let Some(p)=s.breadcrumb_paths.get(i).cloned(){s.navigate(p,true);}},
                    _=>{}
                }
                update_inspector(s);
                if let Some(c)=&s.controls{SetWindowTextW(c.status,wide(&s.status_text).as_ptr());}
            }
            0
        }
        WM_DESTROY=>{PostQuitMessage(0);0}
        _=>DefWindowProcW(hwnd,msg,w,l)
    }
}

fn main(){
    unsafe{
        let instance=GetModuleHandleW(null());
        let class=wide("LumenNativeExplorerWindow");
        let wc=WNDCLASSW{style:CS_HREDRAW|CS_VREDRAW,lpfnWndProc:Some(wndproc),hInstance:instance,
            hIcon:LoadIconW(instance,1 as *const u16),hCursor:LoadCursorW(null_mut(),IDC_ARROW),hbrBackground:(windows_sys::Win32::Graphics::Gdi::COLOR_WINDOW+1) as _,
            lpszMenuName:null(),lpszClassName:class.as_ptr(),cbClsExtra:0,cbWndExtra:0};
        RegisterClassW(&wc);
        let hwnd=CreateWindowExW(0,class.as_ptr(),wide("Lumen File Explorer  ·  Project Nova").as_ptr(),WS_OVERLAPPEDWINDOW|WS_CLIPCHILDREN,
            CW_USEDEFAULT,CW_USEDEFAULT,1320,850,null_mut(),null_mut(),instance,null());
        if hwnd.is_null(){MessageBoxW(null_mut(),wide("Could not create the Lumen window.").as_ptr(),wide("Lumen").as_ptr(),MB_OK|MB_ICONERROR);return;}
        ShowWindow(hwnd,SW_SHOW);UpdateWindow(hwnd);
        let mut msg:MSG=std::mem::zeroed();
        while GetMessageW(&mut msg,null_mut(),0,0)>0{TranslateMessage(&msg);DispatchMessageW(&msg);}
    }
}
