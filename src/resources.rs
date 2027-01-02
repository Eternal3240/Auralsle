//! 媒体后台任务的进程级上限，以及有容量限制的本机资源记录。
use std::{path::{Path,PathBuf},sync::{atomic::{AtomicBool,AtomicUsize,Ordering},Mutex},time::{Duration,Instant}};

static ROOT_EXIT_ALLOWED: AtomicBool = AtomicBool::new(false);

/// 允许主岛窗口或进程按预期退出（如托盘退出、更新安装、重启动作、系统注销）。
pub fn allow_root_exit() {
    ROOT_EXIT_ALLOWED.store(true, Ordering::Release);
}

/// 当前是否已显式授权退出；为 false 时拦截意外的 `WM_CLOSE` / `CloseRequested`。
pub fn is_root_exit_allowed() -> bool {
    ROOT_EXIT_ALLOWED.load(Ordering::Acquire)
}

pub struct Lane { pub name:&'static str, limit:usize, active:AtomicUsize, started:AtomicUsize, denied:AtomicUsize }
impl Lane {
    pub const fn new(name:&'static str,limit:usize)->Self{Self{name,limit,active:AtomicUsize::new(0),started:AtomicUsize::new(0),denied:AtomicUsize::new(0)}}
    pub fn acquire(&'static self)->Option<Lease>{
        if self.active.try_update(Ordering::AcqRel,Ordering::Relaxed,|n|(n<self.limit).then_some(n+1)).is_err(){self.denied.fetch_add(1,Ordering::Relaxed);return None;}
        self.started.fetch_add(1,Ordering::Relaxed);Some(Lease(self))
    }
    pub fn spawn(&'static self,run:impl FnOnce()+Send+'static)->Option<std::thread::JoinHandle<()>>{
        self.acquire()?.spawn(run)
    }
    pub fn active(&self)->usize{self.active.load(Ordering::Acquire)}
}
pub struct Lease(&'static Lane);
impl Lease {
    pub fn spawn(self,run:impl FnOnce()+Send+'static)->Option<std::thread::JoinHandle<()>>{
        std::thread::Builder::new().name(self.0.name.into()).spawn(move||{let _lease=self;run();}).ok()
    }
}
impl Drop for Lease {fn drop(&mut self){self.0.active.fetch_sub(1,Ordering::Release);}}

pub static POLLER:Lane=Lane::new("auralsle-media",1);
// 允许旧实例正在退出与新实例短暂交接；阻塞任务跨缓存重建仍受此上限约束。
pub static ARTWORK:Lane=Lane::new("auralsle-artwork",2);
pub static COVER:Lane=Lane::new("auralsle-cover",2);
pub static LYRICS:Lane=Lane::new("auralsle-lyrics",2);
pub static NATIVE_LYRICS:Lane=Lane::new("auralsle-native-lyrics",2);
pub static CONTROL:Lane=Lane::new("auralsle-control",1);
/// 音量混合器读写；驱动卡住时最多占住这一个线程。
pub static VOLUME:Lane=Lane::new("auralsle-volume",1);
pub static ASYNC:Lane=Lane::new("winrt-request",4);
pub static ASYNC_ARTWORK:Lane=Lane::new("winrt-artwork",2);
static MONITOR:Lane=Lane::new("auralsle-diagnostics",1);
pub static TIMEOUTS:AtomicUsize=AtomicUsize::new(0);
pub static REJECTED_DATA:AtomicUsize=AtomicUsize::new(0);
pub static CONTROL_DROPPED:AtomicUsize=AtomicUsize::new(0);
pub static TEXTURES:AtomicUsize=AtomicUsize::new(0);
pub static TEXTURE_BYTES:AtomicUsize=AtomicUsize::new(0);
pub static GALLEYS:AtomicUsize=AtomicUsize::new(0);
/// 主界面画了多少帧（每次采样后清零）：闲置时本应很低，持续接近 60 帧/秒说明有东西在空转重绘。
pub static FRAMES:AtomicUsize=AtomicUsize::new(0);
/// 本帧插件定时、结果回收和提醒的耗时（微秒），慢帧记录分段用。
pub static PLUGIN_FRAME_US:AtomicUsize=AtomicUsize::new(0);

struct Pending { _lease:Lease, ready:Box<dyn Fn()->bool+Send>, after:Instant }
pub struct PendingRequests(Mutex<Vec<Pending>>);
impl PendingRequests {
    pub const fn new()->Self{Self(Mutex::new(Vec::new()))}
    pub fn retain(&self,lease:Lease,ready:impl Fn()->bool+Send+'static,after:Instant){
        self.0.lock().unwrap_or_else(|e|e.into_inner()).push(Pending{_lease:lease,ready:Box::new(ready),after});
    }
    pub fn reap(&self,now:Instant){self.0.lock().unwrap_or_else(|e|e.into_inner()).retain(|pending|now<pending.after || !(pending.ready)());}
}
pub static PENDING:PendingRequests=PendingRequests::new();

#[derive(Clone,Copy,Debug,Default)]
pub struct Snapshot {pub private_bytes:usize,pub working_bytes:usize,pub handles:u32,pub threads:u32}
impl Snapshot {
    pub fn abnormal(&self)->bool{self.private_bytes>=512*1024*1024 || self.threads>=128 || self.handles>=4096}
    /// 远超正常范围（正常约 20–40 线程、500–600 句柄、几百 MB）：继续运行会拖慢用户电脑。
    pub fn severe(&self)->bool{self.private_bytes>=1536*1024*1024 || self.threads>=400 || self.handles>=16384}
}

/// 资源保护：连续两次采样都严重超标时「熔断」，由界面暂停音乐读取与歌词等后台任务。
/// 只能触发一次，重启岛仔后恢复；单次尖峰不会触发。
pub struct Guard {strikes:AtomicUsize,tripped:std::sync::atomic::AtomicBool}
impl Guard {
    pub const fn new()->Self{Self{strikes:AtomicUsize::new(0),tripped:std::sync::atomic::AtomicBool::new(false)}}
    /// 返回 true 表示这次采样刚好触发熔断。
    pub fn observe(&self,value:&Snapshot)->bool{
        if !value.severe(){self.strikes.store(0,Ordering::Relaxed);return false;}
        self.strikes.fetch_add(1,Ordering::Relaxed)+1>=2 && !self.tripped.swap(true,Ordering::AcqRel)
    }
    pub fn tripped(&self)->bool{self.tripped.load(Ordering::Acquire)}
}
pub static GUARD:Guard=Guard::new();

#[cfg(windows)]
pub fn snapshot()->Option<Snapshot>{
    use std::ffi::c_void;
    #[repr(C)] #[derive(Default)]
    struct Memory {size:u32,faults:u32,peak:usize,working:usize,paged_peak:usize,paged:usize,nonpaged_peak:usize,nonpaged:usize,pagefile:usize,pagefile_peak:usize,private:usize}
    #[repr(C)] #[derive(Default)]
    struct Thread {size:u32,usage:u32,id:u32,owner:u32,base:i32,delta:i32,flags:u32}
    #[link(name="kernel32")]
    extern "system" {
        fn GetCurrentProcess()->*mut c_void;
        fn GetCurrentProcessId()->u32;
        fn K32GetProcessMemoryInfo(process:*mut c_void,memory:*mut Memory,size:u32)->i32;
        fn GetProcessHandleCount(process:*mut c_void,count:*mut u32)->i32;
        fn CreateToolhelp32Snapshot(flags:u32,pid:u32)->*mut c_void;
        fn Thread32First(snapshot:*mut c_void,entry:*mut Thread)->i32;
        fn Thread32Next(snapshot:*mut c_void,entry:*mut Thread)->i32;
        fn CloseHandle(handle:*mut c_void)->i32;
    }
    unsafe {
        let mut memory=Memory{size:std::mem::size_of::<Memory>()as u32,..Default::default()};let mut handles=0;
        if K32GetProcessMemoryInfo(GetCurrentProcess(),&mut memory,memory.size)==0 || GetProcessHandleCount(GetCurrentProcess(),&mut handles)==0{return None;}
        let snapshot=CreateToolhelp32Snapshot(4,0);if snapshot as isize == -1{return None;}
        let mut entry=Thread{size:std::mem::size_of::<Thread>()as u32,..Default::default()};let mut threads=0;
        let mut valid=Thread32First(snapshot,&mut entry);
        while valid!=0 {if entry.owner==GetCurrentProcessId(){threads+=1;}valid=Thread32Next(snapshot,&mut entry);}
        CloseHandle(snapshot);Some(Snapshot{private_bytes:memory.private,working_bytes:memory.working,handles,threads})
    }
}
#[cfg(not(windows))]
pub fn snapshot()->Option<Snapshot>{None}

const LOG_LIMIT:u64=512*1024;
fn append(directory:&Path,line:&str)->std::io::Result<()> {append_rotating(directory,"resources",LOG_LIMIT,line)}

/// 追加到 `<name>.log`，超过上限时整份滚动为 `<name>.previous.log`，两份合计不超过 2 倍上限。
fn append_rotating(directory:&Path,name:&str,limit:u64,line:&str)->std::io::Result<()> {
    use std::io::Write;
    if line.len()as u64>limit{return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput,"resource record too large"));}
    std::fs::create_dir_all(directory)?;
    let path=directory.join(format!("{name}.log"));
    if std::fs::metadata(&path).map_or(0,|m|m.len())+line.len()as u64>limit {
        let previous=directory.join(format!("{name}.previous.log"));
        if previous.exists(){std::fs::remove_file(&previous)?;}
        std::fs::rename(&path,previous)?;
    }
    std::fs::OpenOptions::new().create(true).append(true).open(path)?.write_all(line.as_bytes())
}

/// 功能诊断日志（如歌词查找过程）：每份最多 256KB，写入失败不影响功能。
pub fn append_log(directory:&Path,file:&str,line:&str){
    let name=file.strip_suffix(".log").unwrap_or(file);
    let mut line:String=line.trim_end().chars().take(2048).collect();line.push('\n');
    let _=append_rotating(directory,name,256*1024,&line);
}

fn record(value:Snapshot)->String {
    use std::fmt::Write;
    let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
    let mut line=format!("time={now} build={} pid={} private={} working={} handles={} threads={} abnormal={} timeouts={} rejected_data={} control_dropped={} textures={} texture_bytes={} galleys={}",
        option_env!("AURALSLE_BUILD_LABEL").or(option_env!("CARGO_PKG_VERSION")).unwrap_or("test"),std::process::id(),value.private_bytes,value.working_bytes,value.handles,value.threads,value.abnormal(),
        TIMEOUTS.load(Ordering::Relaxed),REJECTED_DATA.load(Ordering::Relaxed),CONTROL_DROPPED.load(Ordering::Relaxed),TEXTURES.load(Ordering::Relaxed),TEXTURE_BYTES.load(Ordering::Relaxed),GALLEYS.load(Ordering::Relaxed));
    // 距上次采样的平均帧率（采样间隔 5～30 秒不等，按实际间隔换算）。
    static LAST:Mutex<Option<Instant>>=Mutex::new(None);
    let since=LAST.lock().unwrap_or_else(|e|e.into_inner()).replace(Instant::now()).map(|at|at.elapsed().as_secs_f64());
    let frames=FRAMES.swap(0,Ordering::Relaxed);
    let _=write!(line," fps={}",since.filter(|s|*s>0.5).map_or("-".into(),|s|format!("{:.1}",frames as f64/s)));
    let ([timeout,outdated,lost,oom,other],submitted)=eframe::egui_wgpu::winit::take_surface_failures();
    if timeout+outdated+lost+oom+other+submitted>0 {
        let _=write!(line," wgpu_skipped={} wgpu_surface_timeout={timeout} wgpu_surface_outdated={outdated} wgpu_surface_lost={lost} wgpu_surface_oom={oom} wgpu_surface_other={other} wgpu_skip_submit={submitted}",timeout+outdated+lost+oom+other);
    }
    for lane in [&POLLER,&ARTWORK,&COVER,&LYRICS,&NATIVE_LYRICS,&CONTROL,&VOLUME,&ASYNC,&ASYNC_ARTWORK,&MONITOR] {
        let _=write!(line," {}={}/{}/{}/{}",lane.name,lane.active(),lane.limit,lane.started.load(Ordering::Relaxed),lane.denied.load(Ordering::Relaxed));
    }
    line.push('\n');line
}

/// 持有期间每 30 秒采样；销毁后唤醒退出，不让界面等待后台线程。
pub struct Monitor { _stop:std::sync::mpsc::Sender<()> }
impl Monitor {
    pub fn start(directory:PathBuf)->Option<Self>{
        let (stop,rx)=std::sync::mpsc::channel();
        MONITOR.spawn(move||{
            // 启动完成后 2 秒首次主动整理工作集，回收 87MB 字体映射与初始化暂存页
            if rx.recv_timeout(Duration::from_secs(2)) != Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                return;
            }
            trim_working_set();
            let mut last_trim = Instant::now();
            loop {
                // 正常时 15 秒采样一次；仅在未进行实时投屏且工作集较高、距上次整理 >=120s 时温和回收，
                // 避免并发抓屏/大缓冲区导致每 15s 反复 K32EmptyWorkingSet 触发全进程缺页卡死。
                let mut interval=Duration::from_secs(15);
                if let Some(value)=snapshot(){
                    let streaming = crate::lan_share::screen_stream::is_stream_active();
                    if !streaming
                        && value.working_bytes > 150 * 1024 * 1024
                        && last_trim.elapsed() >= Duration::from_secs(120)
                    {
                        trim_working_set();
                        last_trim = Instant::now();
                    }
                    let line=record(value);
                    let _=append(&directory,&line);
                    if value.abnormal(){let _=std::fs::write(directory.join("last-resource-anomaly.log"),&line);interval=Duration::from_secs(5);}
                    if GUARD.observe(&value){let _=std::fs::write(directory.join("resource-guard.log"),format!("已自动暂停音乐信息、封面与歌词读取\n{line}"));}
                }
                if rx.recv_timeout(interval)!=Err(std::sync::mpsc::RecvTimeoutError::Timeout){break;}
            }
        })?;
        Some(Self{_stop:stop})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blocked_jobs_have_a_process_wide_bound_and_release_their_slots(){
        static LANE:Lane=Lane::new("resource-test",2);
        let (tx,rx)=std::sync::mpsc::channel::<()>();let (tx2,rx2)=std::sync::mpsc::channel::<()>();
        let a=LANE.spawn(move||{let _=rx.recv();}).unwrap();let b=LANE.spawn(move||{let _=rx2.recv();}).unwrap();
        for _ in 0..10_000 {assert!(LANE.spawn(||panic!("不得启动额外任务")).is_none());}
        assert_eq!(LANE.active(),2);drop((tx,tx2));a.join().unwrap();b.join().unwrap();
        assert_eq!(LANE.active(),0);LANE.spawn(||{}).unwrap().join().unwrap();
    }
    #[test]
    fn cancellation_does_not_release_a_still_running_request(){
        static LANE:Lane=Lane::new("async-test",1);
        let pending=PendingRequests::new();let completed=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag=completed.clone();let now=Instant::now();
        pending.retain(LANE.acquire().unwrap(),move||flag.load(Ordering::Relaxed),now+Duration::from_secs(30));
        for second in 0..120 {pending.reap(now+Duration::from_secs(second));assert!(LANE.acquire().is_none());}
        completed.store(true,Ordering::Relaxed);pending.reap(now+Duration::from_secs(120));assert!(LANE.acquire().is_some());
    }
    #[test]
    fn diagnostic_history_rotates_and_rejects_oversized_records(){
        let root=std::env::temp_dir().join(format!("auralsle-resource-log-{}",std::process::id()));
        let line="x".repeat(LOG_LIMIT as usize/3);
        for _ in 0..12{append(&root,&line).unwrap();}
        assert!(append(&root,&"x".repeat(LOG_LIMIT as usize+1)).is_err());
        for name in ["resources.log","resources.previous.log"] {let path=root.join(name);assert!(std::fs::metadata(&path).unwrap().len()<=LOG_LIMIT);std::fs::remove_file(path).unwrap();}
        std::fs::remove_dir(root).unwrap();
        let line=record(Snapshot::default());assert!(line.len()<4096);assert!(line.contains("auralsle-cover="));assert!(line.contains(" fps="));
    }
    #[test]
    fn guard_trips_once_after_two_consecutive_severe_samples(){
        let guard=Guard::new();
        let normal=Snapshot{private_bytes:300*1024*1024,threads:30,handles:600,..Default::default()};
        let leaking=Snapshot{threads:9078,handles:58916,..normal};
        assert!(!guard.observe(&leaking),"单次尖峰不熔断");
        assert!(!guard.observe(&normal));assert!(!guard.observe(&leaking));
        assert!(guard.observe(&leaking),"连续两次严重超标才熔断");assert!(guard.tripped());
        assert!(!guard.observe(&leaking),"只通知一次");
        for value in [Snapshot{private_bytes:2*1024*1024*1024,..normal},Snapshot{handles:20000,..normal},Snapshot{threads:500,..normal}] {assert!(value.severe());}
        assert!(!normal.severe() && !Snapshot{private_bytes:900*1024*1024,threads:120,handles:4000,..normal}.severe(),"偏高但未失控时不打断用户");
    }
    #[test]
    fn feature_logs_rotate_and_cap_each_line(){
        let root=std::env::temp_dir().join(format!("auralsle-feature-log-{}",std::process::id()));
        for _ in 0..400 {append_log(&root,"lyrics.log",&"字".repeat(5000));}
        for name in ["lyrics.log","lyrics.previous.log"] {
            let path=root.join(name);let text=std::fs::read_to_string(&path).unwrap();
            assert!(text.len()<=256*1024);assert!(text.lines().all(|line|line.chars().count()==2048));
            std::fs::remove_file(path).unwrap();
        }
        std::fs::remove_dir(root).unwrap();
    }
    #[cfg(windows)]
    #[test]
    fn sampling_does_not_leak_snapshot_handles(){
        // 句柄数是整个测试进程的，并行的其他测试也会开关线程和连接；取三轮中增长最小的一轮判断。
        // 真正的泄漏每次采样至少多一个句柄，100 次采样会多出上百个，三轮都会超标。
        let growth=(0..3).map(|_|{
            let before=snapshot().unwrap();for _ in 0..100{let sample=snapshot().unwrap();assert!(sample.threads>0 && sample.private_bytes>0);}
            snapshot().unwrap().handles.saturating_sub(before.handles)
        }).min().unwrap();
        assert!(growth<=8,"采样 100 次后句柄增长 {growth} 个");
    }
}


/// 主动回收进程冷内存页与空闲堆块（释放 CRT/Win32 堆空闲提交页与冷物理页面，不再周期性关闭 PDH 查询句柄以免重建卡顿）。
pub fn trim_working_set() {
    #[cfg(windows)]
    unsafe {
        use std::ffi::c_void;
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcess() -> *mut c_void;
            fn GetProcessHeap() -> *mut c_void;
            fn HeapCompact(heap: *mut c_void, flags: u32) -> usize;
            fn SetProcessWorkingSetSizeEx(
                process: *mut c_void,
                min: usize,
                max: usize,
                flags: u32,
            ) -> i32;
            fn K32EmptyWorkingSet(process: *mut c_void) -> i32;
        }
        extern "C" {
            fn _heapmin() -> i32;
        }
        let _ = _heapmin();
        let heap = GetProcessHeap();
        if !heap.is_null() {
            let _ = HeapCompact(heap, 0);
        }
        let proc = GetCurrentProcess();
        let _ = SetProcessWorkingSetSizeEx(proc, usize::MAX, usize::MAX, 0);
        let _ = K32EmptyWorkingSet(proc);
    }
}

/// 异步后台回收空闲工作集与缓存页，绝不在 UI 线程同步触发工作集清空与全页错误。
pub fn trim_working_set_async() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static TRIMMING: AtomicBool = AtomicBool::new(false);
    if TRIMMING.swap(true, Ordering::AcqRel) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("auraisle-mem-trim".into())
        .spawn(|| {
            struct Guard;
            impl Drop for Guard {
                fn drop(&mut self) {
                    TRIMMING.store(false, Ordering::Release);
                }
            }
            let _guard = Guard;
            std::thread::sleep(std::time::Duration::from_millis(60));
            trim_working_set();
        });
    if spawned.is_err() {
        TRIMMING.store(false, Ordering::Release);
    }
}
