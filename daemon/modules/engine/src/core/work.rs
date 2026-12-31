//! 優先度つきの同時実行の枠と、その上に載る一覧・背景処理の資源。
//!
//! 処理は 3 つの段（[`WorkClass`]）のどれかに属する。資源ごとに [`WorkPriorityPool`] を 1 つ持ち、次の規則で開始を決める。
//!
//! - Interactive は、ユーザーが今まさに待っている 1 件（表示中の画像、再生中の動画のセグメントなど）である。
//!   共有の枠に加えて、Interactive だけが使える予約の枠を持つ。
//! - Foreground は、同じ資源で Interactive が動いているか待っている間は始めない。
//! - Background は、どの資源でも Interactive か Foreground が動いているか待っている間は始めない。
//!   Background は共有の枠を使わず、専用の枠だけを使う。上位の段が Background の終わりを待つことはないので、
//!   Background が 2 つ目の資源を待って止まっても、上位の段を巻き込んで止まらない。
//!
//! 始まった処理は止めない。同じ段の中では、待ち始めた順に始める。上位の段が続く間、下位の段は始まらない。
//!
//! Background を保留するかどうかは、枠を使っている処理と待ちに加えて、[`WorkPriorityPool::occupy`] で数えているものも見る。
//!
//! 待ちの札（[`WorkTicket`]）の状態は、待ち行列に入っているかどうかだけで決まる。次の 2 つを守る。
//!
//! - 起こし損ねない。状態が変わって、待っている側が始められるようになり得るときは、必ず通知する。
//!   待つ側は、通知を受ける用意（`enable`）をしてから状態を確かめる。
//! - 誰も待っていない札が行列に残らない。行列から外すのは、枠を得た札、drop された札、[`WorkRaiseHandle::discard`] された札だけで、
//!   すべて 1 つの lock の中で行う。残った札は、その段の保留を止め続けてしまう。
//!
//! 変換の枠（[`WorkPools`]）と I/O の枠（[`IoPools`]）は、この順にだけ重ねて取る。I/O の枠を持ったまま変換の枠を待つと、
//! 逆の順に取った処理と互いに待ち合って止まる。順序は [`WorkScope`] と [`IoScope`] の借用で守る。
//!
//! 一覧の files と stream、1 件の Entry の読み取りの 3 つの資源もここに持つ。HTTP の受付数や他の storage 操作は制限しない。
use std::{
    collections::VecDeque,
    future::Future,
    marker::PhantomData,
    pin::pin,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use tokio::sync::Notify;
use tracing::{Instrument as _, Span};

use crate::prelude::*;

/// 処理の段。上の段ほど先に始まる（[`WorkScheduler`]）。
///
/// 段は処理を始める時点で、呼び出した側が明示的に渡す。暗黙に引き継ぐ値は持たないので、
/// storage の読み取りや外部プロセスの起動はすべて `class` を引数に取る。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WorkClass {
    /// ユーザーが今まさに待っている 1 件。
    Interactive,
    /// 一覧、検索、グリッドのサムネイルなど、画面に出す処理。
    Foreground,
    /// timeline の取り込みなど、待たれていない処理。
    Background,
}
impl WorkClass {
    /// 上の段から順に並べたすべての段。
    pub const ALL: [Self; 3] = [Self::Interactive, Self::Foreground, Self::Background];
}

/// The right to take a slot of [`WorkPools`], held by one piece of work.
///
/// Taking a conversion slot borrows the scope mutably, and an [`IoScope`] made from it borrows it for as long as an I/O slot or a listing stream lives.
/// Waiting for a conversion slot while holding an I/O slot therefore does not compile.
///
/// ```
/// # use omnius_pxna_engine::service::work::*;
/// # async fn nested(pool: &WorkPriorityPool, take_io: impl AsyncFn(IoScope<'_>) -> WorkPermit<'_>) -> omnius_pxna_engine::Result<()> {
/// # #[allow(clippy::disallowed_methods)]
/// let mut scope = WorkScope::new();
/// let conversion = pool.ticket(WorkClass::Foreground).acquire(&mut scope).await?;
/// let io = take_io(conversion.io(WorkClass::Foreground)).await;
/// # drop(io);
/// # drop(conversion);
/// # Ok(())
/// # }
/// ```
///
/// ```compile_fail,E0502
/// # use omnius_pxna_engine::service::work::*;
/// # async fn reversed(pool: &WorkPriorityPool, take_io: impl AsyncFn(IoScope<'_>) -> WorkPermit<'_>) -> omnius_pxna_engine::Result<()> {
/// # #[allow(clippy::disallowed_methods)]
/// let mut scope = WorkScope::new();
/// let io = take_io(scope.io(WorkClass::Foreground)).await;
/// let conversion = pool.ticket(WorkClass::Foreground).acquire(&mut scope).await?; // error[E0502]
/// # Ok(())
/// # }
/// ```
///
/// The borrow checker cannot see a second scope, or an [`IoScope::detached`] slot, that the same work holds.
/// `clippy.toml` therefore disallows [`WorkScope::new`], and each place that allows it states why no I/O slot is held there.
pub struct WorkScope {
    _private: (),
}

impl WorkScope {
    /// Starts work that takes a conversion slot. The caller must hold no slot of [`IoPools`].
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self { _private: () }
    }

    /// The scope for reads before the conversion slot is taken, or after it is returned.
    pub fn io(&self, class: WorkClass) -> IoScope<'_> {
        IoScope { class, _scope: PhantomData }
    }
}

/// The right to take slots of [`IoPools`], and the class in which the reads start.
#[derive(Clone, Copy)]
pub struct IoScope<'a> {
    class: WorkClass,
    _scope: PhantomData<&'a WorkScope>,
}

impl IoScope<'static> {
    /// The scope of work that takes no conversion slot, and of a task that outlives the scope of its caller.
    /// Work that has a [`WorkScope`] or a conversion slot derives its scope from that instead.
    pub fn detached(class: WorkClass) -> Self {
        Self { class, _scope: PhantomData }
    }
}

impl IoScope<'_> {
    pub fn class(&self) -> WorkClass {
        self.class
    }
}

/// ファイルを読む処理の枠。変換の枠（[`WorkPools`]）を持ったまま取ってよいが、逆の順には取れない（[`WorkScope`]）。
pub struct IoPools {
    /// ファイルを読む処理（一覧の走査、EXIF の読み取り、archive の探査など）の資源。
    files: IoPool,
    /// Reads of the attributes of one entry. They are apart from `files`, where a batch of a listing holds its slot for up to 64 reads.
    entries: IoPool,
    streams: IoPool,
}

/// 子の有無の探査が取る 2 つの枠。`worker` は属性の取得、`stream` は stream の受付である。
pub struct WorkProbe {
    pub worker: WorkPermit<'static>,
    pub stream: WorkPermit<'static>,
}

impl Default for IoPools {
    fn default() -> Self {
        Self::new(&Arc::new(WorkScheduler::default()))
    }
}
impl IoPools {
    /// ファイルを読む処理。Interactive と Foreground で 3、Background に 1。
    const FILE_LIMITS: WorkPoolLimits = WorkPoolLimits {
        shared: 3,
        interactive: 0,
        background: 1,
    };
    /// The attributes of one entry. The shared slots are as many as the items that detail requests resolve at the same time.
    const ENTRY_LIMITS: WorkPoolLimits = WorkPoolLimits {
        shared: 4,
        interactive: 0,
        background: 1,
    };
    /// 一覧の stream の受付。Interactive と Foreground で 12、Background に 4。
    const STREAM_LIMITS: WorkPoolLimits = WorkPoolLimits {
        shared: 12,
        interactive: 0,
        background: 4,
    };

    /// `scheduler` の資源として、一覧の files と stream、1 件の Entry の読み取りの枠を足す。
    pub fn new(scheduler: &Arc<WorkScheduler>) -> Self {
        Self {
            files: IoPool(scheduler.pool(Self::FILE_LIMITS)),
            entries: IoPool(scheduler.pool(Self::ENTRY_LIMITS)),
            streams: IoPool(scheduler.pool(Self::STREAM_LIMITS)),
        }
    }
    pub fn files(&self) -> &IoPool {
        &self.files
    }
    /// The resource of the reads of one entry.
    pub fn entries(&self) -> &IoPool {
        &self.entries
    }
    /// stream の受付の資源。
    pub fn streams(&self) -> &IoPool {
        &self.streams
    }
    /// 待たずに始められるときだけ、子の有無の探査の枠を取る。Background の files か stream に待ちがあれば取らない。
    pub fn try_probe(&self) -> Option<WorkProbe> {
        let io = IoScope::detached(WorkClass::Background);
        let stream = self.streams.try_acquire(io)?;
        let worker = self.files.try_acquire(io)?;
        Some(WorkProbe { worker, stream })
    }
    /// Background の処理として動くときだけ、その処理の枠を取る。
    pub async fn background<'a>(&self, io: IoScope<'a>) -> Result<Option<WorkPermit<'a>>> {
        if io.class() == WorkClass::Background {
            Ok(Some(self.files.acquire(io).await?))
        } else {
            Ok(None)
        }
    }
}

const CLASSES: usize = 3;

impl WorkClass {
    fn index(self) -> usize {
        match self {
            Self::Interactive => 0,
            Self::Foreground => 1,
            Self::Background => 2,
        }
    }
}

/// 1 つの資源の枠の数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkPoolLimits {
    /// Interactive と Foreground が使う枠。
    pub shared: usize,
    /// 共有の枠とは別に、Interactive だけが使う枠。
    pub interactive: usize,
    /// Background だけが使う枠。
    pub background: usize,
}

#[derive(Default)]
struct WorkPoolState {
    limits: Option<WorkPoolLimits>,
    /// 枠を使って動いている数。
    running: [usize; CLASSES],
    /// 枠を使わずに、動いているものとして数える数（[`WorkPriorityPool::occupy`]）。
    occupied: [usize; CLASSES],
    waiting: [VecDeque<u64>; CLASSES],
}

impl WorkPoolState {
    fn limits(&self) -> WorkPoolLimits {
        self.limits.expect("a registered pool has limits")
    }

    /// 待ち行列にいる `id` の、今の段。行列にいなければ（枠を得たか、外されたか）`None`。
    fn class_of(&self, id: u64) -> Option<WorkClass> {
        WorkClass::ALL.into_iter().find(|class| self.waiting[class.index()].contains(&id))
    }

    /// 待ち行列から `id` を外す。外したときだけ `true`。
    fn remove(&mut self, id: u64) -> bool {
        let Some(class) = self.class_of(id) else {
            return false;
        };
        self.waiting[class.index()].retain(|waiter| *waiter != id);
        true
    }

    /// `id` を、より上の段の行列へ移す。`id` は到着順（番号順）の位置に入るので、同じ段の中の順序は変わらない。
    fn raise(&mut self, id: u64, target: WorkClass) -> bool {
        let Some(current) = self.class_of(id) else {
            return false;
        };
        if target.index() >= current.index() {
            return false;
        }
        self.waiting[current.index()].retain(|waiter| *waiter != id);
        let queue = &mut self.waiting[target.index()];
        let position = queue.iter().position(|waiter| *waiter > id).unwrap_or(queue.len());
        queue.insert(position, id);
        true
    }

    fn busy(&self, class: WorkClass) -> bool {
        let index = class.index();
        self.running[index] + self.occupied[index] + self.waiting[index].len() > 0
    }

    /// 枠に空きがあるか。Interactive は予約の枠から先に使う。
    fn has_room(&self, class: WorkClass) -> bool {
        let limits = self.limits();
        let interactive = self.running[WorkClass::Interactive.index()];
        let in_shared = interactive.saturating_sub(limits.interactive) + self.running[WorkClass::Foreground.index()];
        match class {
            WorkClass::Interactive => interactive < limits.interactive || in_shared < limits.shared,
            WorkClass::Foreground => in_shared < limits.shared,
            WorkClass::Background => self.running[WorkClass::Background.index()] < limits.background,
        }
    }
}

struct WorkSchedulerState {
    pools: Vec<WorkPoolState>,
}

impl WorkSchedulerState {
    /// `waiter` が待ち行列の先頭にいる（`None` なら同じ段に待ちがない）とき、`class` の処理を `pool` で始めてよいか。
    fn can_start(&self, pool: usize, class: WorkClass, waiter: Option<u64>) -> bool {
        let state = &self.pools[pool];
        let queue = &state.waiting[class.index()];
        let first = match waiter {
            Some(waiter) => queue.front() == Some(&waiter),
            None => queue.is_empty(),
        };
        let held = match class {
            WorkClass::Interactive => false,
            WorkClass::Foreground => state.busy(WorkClass::Interactive),
            WorkClass::Background => self.pools.iter().any(|pool| pool.busy(WorkClass::Interactive) || pool.busy(WorkClass::Foreground)),
        };
        first && !held && state.has_room(class)
    }
}

/// すべての資源の枠と、その待ちを持つ。Background の保留はすべての資源を見るので、1 つの lock で守る。
pub struct WorkScheduler {
    state: Mutex<WorkSchedulerState>,
    wake: Notify,
    next_ticket: AtomicU64,
}

impl Default for WorkScheduler {
    fn default() -> Self {
        Self {
            state: Mutex::new(WorkSchedulerState { pools: Vec::new() }),
            wake: Notify::new(),
            next_ticket: AtomicU64::new(0),
        }
    }
}

impl WorkScheduler {
    /// 資源を 1 つ足す。
    pub fn pool(self: &Arc<Self>, limits: WorkPoolLimits) -> WorkPriorityPool {
        let mut state = self.state.lock();
        state.pools.push(WorkPoolState {
            limits: Some(limits),
            ..Default::default()
        });
        WorkPriorityPool {
            scheduler: self.clone(),
            index: state.pools.len() - 1,
        }
    }

    /// Runs `f` on a blocking thread while holding the slot of `permit` and `guards` until it really ends.
    /// Dropping the returned future does not stop `f` or release them. The span is carried over.
    pub async fn run_blocking_with<G, T, F>(permit: Option<WorkPermit<'_>>, guards: G, f: F) -> Result<T>
    where
        G: Send + 'static,
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        let span = Span::current();
        let slot = permit.map(|permit| permit.slot);
        tokio::task::spawn_blocking(move || {
            let _slot = slot;
            let _guards = guards;
            span.in_scope(f)
        })
        .await
        .map_err(|error| Error::from_error(error, ErrorKind::TaskError))
    }
}

/// 1 つの資源の枠。複製しても同じ資源を指す。
#[derive(Clone)]
pub struct WorkPriorityPool {
    scheduler: Arc<WorkScheduler>,
    index: usize,
}

/// One of the [`IoPools`]. Its slots are taken with an [`IoScope`].
pub struct IoPool(WorkPriorityPool);

impl IoPool {
    /// Joins the queue at once, and waits for a slot in the returned future. Dropping the future leaves the queue.
    pub fn acquire<'a>(&self, io: IoScope<'a>) -> impl Future<Output = Result<WorkPermit<'a>>> + Send + use<'a> {
        self.0.ticket(io.class()).wait()
    }

    /// Takes a slot only when the work can start without waiting. Fails while others wait in the same class.
    pub fn try_acquire<'a>(&self, io: IoScope<'a>) -> Option<WorkPermit<'a>> {
        self.0.try_slot(io.class()).map(WorkPermit::new)
    }
}

/// 枠を使っている間持つ。drop すると枠を返す。`'a` は、枠を取るのに使った [`WorkScope`] の借用である。
pub struct WorkPermit<'a> {
    slot: WorkSlot,
    _hold: ScopeHold<'a>,
}

/// Keeps the borrow of the scope until the permit is dropped. Without `Drop`, the borrow would end at the last use of the permit.
struct ScopeHold<'a>(PhantomData<&'a WorkScope>);

impl Drop for ScopeHold<'_> {
    fn drop(&mut self) {}
}

/// The slot itself, which moves into the task or the thread that does the work.
struct WorkSlot {
    pool: WorkPriorityPool,
    class: WorkClass,
}

impl Drop for WorkSlot {
    fn drop(&mut self) {
        self.pool.scheduler.state.lock().pools[self.pool.index].running[self.class.index()] -= 1;
        self.pool.scheduler.wake.notify_waiters();
    }
}

impl WorkPermit<'_> {
    fn new(slot: WorkSlot) -> Self {
        Self {
            slot,
            _hold: ScopeHold(PhantomData),
        }
    }

    pub fn class(&self) -> WorkClass {
        self.slot.class
    }

    /// The scope for reads that run while this slot is held.
    pub fn io(&self, class: WorkClass) -> IoScope<'_> {
        IoScope { class, _scope: PhantomData }
    }

    /// 持っている枠のまま `future` を task として動かす。枠は `future` が本当に終わるまで返さない。
    /// 返ってきた future を drop しても、動き出した `future` は止まらず、枠もそのままである。段と Span は引き継ぐ。
    pub async fn run<T, F>(self, future: F) -> Result<T>
    where
        T: Send + 'static,
        F: Future<Output = T> + Send + 'static,
    {
        self.run_with((), future).await
    }

    /// [`Self::run`] に加えて、`guards`（ほかの枠や許可）も `future` が終わるまで持つ。
    pub async fn run_with<G, T, F>(self, guards: G, future: F) -> Result<T>
    where
        G: Send + 'static,
        T: Send + 'static,
        F: Future<Output = T> + Send + 'static,
    {
        let slot = self.slot;
        tokio::spawn(
            async move {
                let _slot = slot;
                let _guards = guards;
                future.await
            }
            .in_current_span(),
        )
        .await
        .map_err(|error| Error::from_error(error, ErrorKind::TaskError))
    }

    /// 持っている枠のまま `f` を blocking thread で動かす。枠は `f` が本当に終わるまで返さない。
    /// 返ってきた future を drop しても、動き出した `f` は止まらず、枠もそのままである。
    pub async fn run_blocking<T, F>(self, f: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        self.run_blocking_with((), f).await
    }

    /// [`Self::run_blocking`] に加えて、`guards`（ほかの枠や許可）も `f` が終わるまで持つ。
    pub async fn run_blocking_with<G, T, F>(self, guards: G, f: F) -> Result<T>
    where
        G: Send + 'static,
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        WorkScheduler::run_blocking_with(Some(self), guards, f).await
    }
}

/// 枠を使わずに、動いているものとして数えている間持つ。
pub struct WorkOccupancy {
    pool: WorkPriorityPool,
    class: WorkClass,
}

impl Drop for WorkOccupancy {
    fn drop(&mut self) {
        self.pool.scheduler.state.lock().pools[self.pool.index].occupied[self.class.index()] -= 1;
        self.pool.scheduler.wake.notify_waiters();
    }
}

/// 枠を待っている札。drop すると、待ち行列から外れる。
pub struct WorkTicket {
    pool: WorkPriorityPool,
    id: u64,
    queued: bool,
}

/// 待っている札の段を上げる、または札を捨てるための持ち手。複製できる。
/// 札はもう枠を得た（または外された）ときは、何もしない。
#[derive(Clone)]
pub struct WorkRaiseHandle {
    pool: WorkPriorityPool,
    id: u64,
}

impl WorkRaiseHandle {
    /// 札を `target` の段へ上げる。待ち行列の中の順序（到着順）は保つ。すでに同じ段か上の段にいる、または待っていないときは何もしない。
    pub fn raise(&self, target: WorkClass) {
        let scheduler = &self.pool.scheduler;
        if scheduler.state.lock().pools[self.pool.index].raise(self.id, target) {
            scheduler.wake.notify_waiters();
        }
    }

    /// 札を待ち行列から外し、待っている [`WorkTicket::acquire`] を `Cancelled` で終わらせる。すでに枠を得ていたら何もしない。
    pub fn discard(&self) {
        let scheduler = &self.pool.scheduler;
        if scheduler.state.lock().pools[self.pool.index].remove(self.id) {
            scheduler.wake.notify_waiters();
        }
    }
}

impl Drop for WorkTicket {
    fn drop(&mut self) {
        if self.queued {
            self.pool.scheduler.state.lock().pools[self.pool.index].remove(self.id);
            self.pool.scheduler.wake.notify_waiters();
        }
    }
}

impl WorkTicket {
    pub fn handle(&self) -> WorkRaiseHandle {
        WorkRaiseHandle {
            pool: self.pool.clone(),
            id: self.id,
        }
    }

    /// 枠が空き、規則で始めてよくなるまで待つ。段は待っている間に上がることがある。
    /// 待つ間に drop されたら何も始まらない。[`WorkRaiseHandle::discard`] で外されたら `Cancelled` を返す。
    pub async fn acquire(self, scope: &mut WorkScope) -> Result<WorkPermit<'_>> {
        let _ = scope;
        self.wait().await
    }

    /// The wait shared by the conversion and the I/O pools. The public methods tie the permit to a scope.
    async fn wait<'a>(mut self) -> Result<WorkPermit<'a>> {
        let scheduler = self.pool.scheduler.clone();
        loop {
            let mut wake = pin!(scheduler.wake.notified());
            wake.as_mut().enable();
            {
                let mut state = scheduler.state.lock();
                let Some(class) = state.pools[self.pool.index].class_of(self.id) else {
                    self.queued = false;
                    return Err(Error::new(ErrorKind::Cancelled).with_internal_message("the ticket was discarded"));
                };
                if state.can_start(self.pool.index, class, Some(self.id)) {
                    let pool = &mut state.pools[self.pool.index];
                    pool.waiting[class.index()].pop_front();
                    pool.running[class.index()] += 1;
                    self.queued = false;
                    drop(state);
                    // 先頭が抜けたので、同じ段の次の待ちが始められるかもしれない。
                    scheduler.wake.notify_waiters();
                    return Ok(WorkPermit::new(WorkSlot { pool: self.pool.clone(), class }));
                }
            }
            wake.await;
        }
    }
}

impl WorkPriorityPool {
    /// 待ちの札を発行する。待つときは [`WorkTicket::acquire`] を使う。
    pub fn ticket(&self, class: WorkClass) -> WorkTicket {
        // 番号は lock の中で振る。lock の外で振ると、番号と行列の並びが食い違い、`raise` の到着順の挿入が崩れる。
        let mut state = self.scheduler.state.lock();
        let id = self.scheduler.next_ticket.fetch_add(1, Ordering::Relaxed);
        state.pools[self.index].waiting[class.index()].push_back(id);
        drop(state);
        WorkTicket {
            pool: self.clone(),
            id,
            queued: true,
        }
    }

    /// 待たずに始められるときだけ枠を取る。同じ段に待ちがあれば取らない。
    pub fn try_acquire<'a>(&self, scope: &'a mut WorkScope, class: WorkClass) -> Option<WorkPermit<'a>> {
        let _ = scope;
        self.try_slot(class).map(WorkPermit::new)
    }

    fn try_slot(&self, class: WorkClass) -> Option<WorkSlot> {
        let mut state = self.scheduler.state.lock();
        if !state.can_start(self.index, class, None) {
            return None;
        }
        state.pools[self.index].running[class.index()] += 1;
        drop(state);
        Some(WorkSlot { pool: self.clone(), class })
    }

    /// 枠を使わずに、`class` の処理がこの資源で動いているものとして数える。
    /// 枠の外で動く処理（動画の変換など）をユーザーが待っている間、下位の段を保留するために使う。
    pub fn occupy(&self, class: WorkClass) -> WorkOccupancy {
        self.scheduler.state.lock().pools[self.index].occupied[class.index()] += 1;
        WorkOccupancy { pool: self.clone(), class }
    }
}

/// `[scheduler]` の設定。画像の変換と外部プロセス（ffmpeg、heif-dec）の同時実行の枠の数。
/// `image_*` は `cpu` の枠、`process_*` は `process_image` の枠、`video_*` は `process_video` の枠である。
/// External processes have two pools: `process_*` for the images that ffmpeg or heif-dec decode, and `video_*` for videos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkOptions {
    /// 画像の変換の共有の枠。
    pub image_slots: usize,
    /// 画像の変換の、Interactive だけが使う枠。
    pub image_interactive_slots: usize,
    /// 外部プロセスの共有の枠。Images only (HEIF, AVIF, JXL, JP2); videos use `video_slots`.
    pub process_slots: usize,
    /// 外部プロセスの、Interactive だけが使う枠。
    pub process_interactive_slots: usize,
    /// The shared slots of ffmpeg runs for videos. They are apart from `process_slots`, so a slow video does not block image decodes.
    pub video_slots: usize,
    /// The slots only Interactive uses in the video pool.
    pub video_interactive_slots: usize,
}

impl Default for WorkOptions {
    fn default() -> Self {
        Self {
            image_slots: 4,
            image_interactive_slots: 1,
            process_slots: 2,
            process_interactive_slots: 1,
            video_slots: 1,
            video_interactive_slots: 1,
        }
    }
}

impl WorkOptions {
    pub fn validate(&self) -> Result<()> {
        if self.image_slots == 0 || self.process_slots == 0 || self.video_slots == 0 {
            return Err(Error::new(ErrorKind::InvalidInput).with_internal_message("scheduler image_slots, process_slots, and video_slots must be greater than zero"));
        }
        Ok(())
    }
}

/// 処理の中身（資源の種類）ごとに分けた、サムネイルと表示用画像の生成が使う資源。
/// 一覧の走査や EXIF の読み取りなど、ファイルを読む処理の資源（`files`）は [`IoPools`] が持つ。
#[derive(Clone)]
pub struct WorkPools {
    /// CPU を使う処理: 画像の変換（decode、縮小、encode）。
    pub cpu: WorkPriorityPool,
    /// External processes for images: ffmpeg and heif-dec for HEIF, AVIF, JXL, and JP2.
    pub process_image: WorkPriorityPool,
    /// ffmpeg runs for videos: frame extraction, and what the video service runs. A slow video does not take a slot of `process_image`.
    pub process_video: WorkPriorityPool,
}

impl WorkPools {
    pub fn new(scheduler: &Arc<WorkScheduler>, options: &WorkOptions) -> Self {
        // Background は今は使わないが、Background の処理から呼ばれても止まらないよう 1 つ持つ。
        Self {
            cpu: scheduler.pool(WorkPoolLimits {
                shared: options.image_slots,
                interactive: options.image_interactive_slots,
                background: 1,
            }),
            process_image: scheduler.pool(WorkPoolLimits {
                shared: options.process_slots,
                interactive: options.process_interactive_slots,
                background: 1,
            }),
            process_video: scheduler.pool(WorkPoolLimits {
                shared: options.video_slots,
                interactive: options.video_interactive_slots,
                background: 1,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use testresult::TestResult;

    use super::*;

    const LIMITS: WorkPoolLimits = WorkPoolLimits {
        shared: 2,
        interactive: 1,
        background: 1,
    };

    /// Turns a wait that would never end into a failure of the test.
    const HANG: std::time::Duration = std::time::Duration::from_secs(30);

    fn pools() -> (WorkPriorityPool, WorkPriorityPool) {
        let scheduler = Arc::new(WorkScheduler::default());
        (scheduler.pool(LIMITS), scheduler.pool(LIMITS))
    }

    /// The output of a future that has to end, such as the wait for a slot that is free.
    async fn ends<F: Future>(future: F) -> TestResult<F::Output> {
        Ok(tokio::time::timeout(HANG, future).await?)
    }

    async fn is_pending<F: Future>(future: std::pin::Pin<&mut F>) -> bool {
        futures::poll!(future).is_pending()
    }

    #[tokio::test]
    async fn interactive_uses_its_reserved_slot_when_the_shared_slots_are_full() -> TestResult {
        let (pool, _) = pools();
        let _a = pool.ticket(WorkClass::Foreground).wait().await?;
        let _b = pool.ticket(WorkClass::Foreground).wait().await?;
        let interactive = pool.ticket(WorkClass::Interactive).wait().await?;
        let second = pool.ticket(WorkClass::Interactive).wait();
        let mut second = pin!(second);
        assert!(is_pending(second.as_mut()).await, "one slot is reserved");
        drop(interactive);
        let _second = ends(second).await?;
        Ok(())
    }

    #[tokio::test]
    async fn foreground_waits_while_interactive_runs_or_waits_in_the_same_pool() -> TestResult {
        let (pool, other) = pools();
        let interactive = pool.ticket(WorkClass::Interactive).wait().await?;
        let foreground = pool.ticket(WorkClass::Foreground).wait();
        let mut foreground = pin!(foreground);
        assert!(is_pending(foreground.as_mut()).await, "nothing starts while Interactive runs, even with room");
        let _elsewhere = other.try_slot(WorkClass::Foreground).ok_or("Foreground of another pool goes on")?;
        drop(interactive);
        let _foreground = ends(foreground).await?;
        Ok(())
    }

    #[tokio::test]
    async fn background_waits_while_any_pool_has_higher_work() -> TestResult {
        let (pool, other) = pools();
        let foreground = other.ticket(WorkClass::Foreground).wait().await?;
        assert!(pool.try_slot(WorkClass::Background).is_none());
        let background = pool.ticket(WorkClass::Background).wait();
        let mut background = pin!(background);
        assert!(is_pending(background.as_mut()).await, "Foreground of another pool holds back Background too");
        drop(foreground);
        let _background = ends(background).await?;
        Ok(())
    }

    #[tokio::test]
    async fn higher_classes_never_wait_for_background_slots() -> TestResult {
        let (pool, _) = pools();
        let _background = pool.ticket(WorkClass::Background).wait().await?;
        let _a = pool.try_slot(WorkClass::Foreground).ok_or("Background uses no shared slot")?;
        let _b = pool.try_slot(WorkClass::Foreground).ok_or("Background uses no shared slot")?;
        Ok(())
    }

    #[tokio::test]
    async fn waiters_of_one_class_start_in_order_and_a_dropped_waiter_leaves_the_queue() -> TestResult {
        let (pool, _) = pools();
        let _a = pool.ticket(WorkClass::Foreground).wait().await?;
        let b = pool.ticket(WorkClass::Foreground).wait().await?;
        let first = pool.ticket(WorkClass::Foreground).wait();
        let second = pool.ticket(WorkClass::Foreground).wait();
        let (mut first, mut second) = (Box::pin(first), pin!(second));
        assert!(is_pending(first.as_mut()).await);
        assert!(is_pending(second.as_mut()).await);
        assert!(pool.try_slot(WorkClass::Foreground).is_none(), "nobody goes ahead of a waiter");
        drop(first);
        drop(b);
        let _second = ends(second).await?;
        Ok(())
    }

    #[tokio::test]
    async fn occupancy_holds_lower_classes_without_using_a_slot() -> TestResult {
        let (pool, _) = pools();
        let occupancy = pool.occupy(WorkClass::Interactive);
        assert!(pool.try_slot(WorkClass::Foreground).is_none());
        let _interactive = pool.try_slot(WorkClass::Interactive).ok_or("it uses no slot")?;
        drop(occupancy);
        drop(_interactive);
        let _foreground = pool.try_slot(WorkClass::Foreground).ok_or("the class may start once it is no longer counted")?;
        Ok(())
    }

    #[tokio::test]
    async fn raising_a_granted_or_dropped_ticket_does_nothing() -> TestResult {
        let (pool, _) = pools();
        let ticket = pool.ticket(WorkClass::Foreground);
        let handle = ticket.handle();
        let permit = ticket.wait().await?;
        handle.raise(WorkClass::Interactive);
        handle.discard();
        let other = pool.try_slot(WorkClass::Foreground).ok_or("no ticket went back to the queue")?;
        assert!(pool.try_slot(WorkClass::Foreground).is_none(), "the permit still holds one of the two slots");
        drop(other);
        drop(permit);
        assert!(pool.try_slot(WorkClass::Background).is_some(), "no waiter is left behind to hold back Background");

        let ticket = pool.ticket(WorkClass::Foreground);
        let handle = ticket.handle();
        drop(ticket);
        handle.raise(WorkClass::Interactive);
        assert!(pool.try_slot(WorkClass::Background).is_some(), "a dropped ticket does not come back to the queue");
        Ok(())
    }

    #[tokio::test]
    async fn discarding_a_waiter_ends_its_acquire_and_leaves_the_queue() -> TestResult {
        let (pool, _) = pools();
        let _a = pool.ticket(WorkClass::Foreground).wait().await?;
        let _b = pool.ticket(WorkClass::Foreground).wait().await?;
        let ticket = pool.ticket(WorkClass::Foreground);
        let handle = ticket.handle();
        let mut waiting = Box::pin(ticket.wait());
        assert!(is_pending(waiting.as_mut()).await);
        handle.discard();
        let error = tokio::time::timeout(std::time::Duration::from_millis(100), waiting).await?.err().ok_or("discarded")?;
        assert_eq!(error.kind(), &ErrorKind::Cancelled);
        drop((_a, _b));
        assert!(pool.try_slot(WorkClass::Background).is_some(), "the discarded waiter holds back no lower class");
        Ok(())
    }

    #[tokio::test]
    async fn run_blocking_keeps_the_permit_until_the_job_ends() -> TestResult {
        let (pool, _) = pools();
        let (started, ready) = tokio::sync::oneshot::channel();
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let job = {
            let pool = pool.clone();
            tokio::spawn(async move {
                pool.ticket(WorkClass::Foreground)
                    .wait()
                    .await
                    .expect("the pool has a slot")
                    .run_blocking(move || {
                        started.send(()).unwrap();
                        wait.recv().unwrap();
                    })
                    .await
            })
        };
        ends(ready).await??;
        job.abort();
        let _ = ends(job).await?;
        assert!(pool.try_slot(WorkClass::Background).is_none(), "the worker still runs after its caller is gone");
        release.send(())?;
        let _next = tokio::time::timeout(HANG, pool.ticket(WorkClass::Background).wait()).await??;
        Ok(())
    }

    #[tokio::test]
    async fn a_ticket_keeps_the_class_it_was_issued_with() -> TestResult {
        let (pool, _) = pools();
        let permit = pool.ticket(WorkClass::Background).wait().await?;
        assert_eq!(permit.class(), WorkClass::Background);
        let value = permit.run_blocking(|| 7).await?;
        assert_eq!(value, 7);
        Ok(())
    }

    #[tokio::test]
    async fn raised_waiters_start_in_arrival_order_in_the_target_class() -> TestResult {
        let (pool, _) = pools();
        let _a = pool.ticket(WorkClass::Foreground).wait().await?;
        let _b = pool.ticket(WorkClass::Foreground).wait().await?;
        let reserved = pool.ticket(WorkClass::Interactive).wait().await?;
        let first = pool.ticket(WorkClass::Foreground);
        let second = pool.ticket(WorkClass::Foreground);
        let third = pool.ticket(WorkClass::Foreground);
        // The later ticket is raised first, and the queue still keeps the order of arrival.
        third.handle().raise(WorkClass::Interactive);
        second.handle().raise(WorkClass::Interactive);
        let (mut first, mut second, mut third) = (Box::pin(first.wait()), Box::pin(second.wait()), Box::pin(third.wait()));
        assert!(is_pending(first.as_mut()).await);
        assert!(is_pending(second.as_mut()).await);
        assert!(is_pending(third.as_mut()).await);
        drop(reserved);
        let second = ends(second).await??;
        assert!(is_pending(third.as_mut()).await, "the ticket that came first leads the Interactive queue");
        assert!(is_pending(first.as_mut()).await, "Foreground does not start while Interactive waits");
        drop(second);
        let _third = ends(third).await??;
        Ok(())
    }

    #[tokio::test]
    async fn discarding_the_front_waiter_lets_the_next_one_start() -> TestResult {
        let (pool, _) = pools();
        let _a = pool.ticket(WorkClass::Foreground).wait().await?;
        let hold = pool.ticket(WorkClass::Foreground).wait().await?;
        let front = pool.ticket(WorkClass::Foreground);
        let next = pool.ticket(WorkClass::Foreground);
        let handle = front.handle();
        let (mut front, mut next) = (Box::pin(front.wait()), Box::pin(next.wait()));
        assert!(is_pending(front.as_mut()).await);
        assert!(is_pending(next.as_mut()).await);
        drop(hold);
        // A slot is free for the front waiter. Once that waiter is discarded, the next one starts.
        handle.discard();
        assert!(ends(front).await?.is_err());
        let _next = ends(next).await??;
        Ok(())
    }

    // Concurrency: threads that issue tickets at the same time must not break the order of arrival. Only the queue itself shows a pair out of order.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn waiter_numbers_follow_the_queue_order_when_threads_issue_tickets_together() -> TestResult {
        let scheduler = Arc::new(WorkScheduler::default());
        let pool = scheduler.pool(LIMITS);
        let mut tasks = Vec::new();
        for _ in 0..8 {
            let pool = pool.clone();
            tasks.push(tokio::spawn(async move { (0..200).map(|_| pool.ticket(WorkClass::Foreground)).collect::<Vec<_>>() }));
        }
        let mut tickets = Vec::new();
        for task in tasks {
            tickets.extend(ends(task).await??);
        }
        let state = scheduler.state.lock();
        let queue = &state.pools[pool.index].waiting[WorkClass::Foreground.index()];
        assert_eq!(queue.len(), 1600);
        assert!(queue.iter().is_sorted(), "the queue is in the order of the numbers");
        drop(state);
        drop(tickets);
        Ok(())
    }

    #[tokio::test]
    async fn run_blocking_with_keeps_the_guards_until_the_job_ends() -> TestResult {
        let (pool, _) = pools();
        let guard = Arc::new(());
        let (started, ready) = tokio::sync::oneshot::channel();
        let (release, wait) = std::sync::mpsc::channel::<()>();
        let permit = pool.ticket(WorkClass::Foreground).wait().await?;
        let job = tokio::spawn(permit.run_blocking_with(guard.clone(), move || {
            started.send(()).unwrap();
            wait.recv().unwrap();
        }));
        ends(ready).await??;
        job.abort();
        let _ = ends(job).await?;
        assert_eq!(Arc::strong_count(&guard), 2, "the job keeps the guard after its caller is gone");
        release.send(())?;
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while Arc::strong_count(&guard) > 1 {
                tokio::task::yield_now().await;
            }
        })
        .await?;
        Ok(())
    }

    #[tokio::test]
    async fn run_keeps_the_permit_and_the_guards_until_the_future_ends() -> TestResult {
        let (pool, _) = pools();
        let guard = Arc::new(());
        let (started, ready) = tokio::sync::oneshot::channel();
        let (release, wait) = tokio::sync::oneshot::channel::<()>();
        let permit = pool.ticket(WorkClass::Background).wait().await?;
        let class = permit.class();
        let job = tokio::spawn(permit.run_with(guard.clone(), async move {
            started.send(()).unwrap();
            wait.await.unwrap();
        }));
        ends(ready).await??;
        assert_eq!(class, WorkClass::Background);
        job.abort();
        let _ = ends(job).await?;
        assert!(pool.try_slot(WorkClass::Background).is_none(), "the task still runs after its caller is gone");
        assert_eq!(Arc::strong_count(&guard), 2);
        release.send(()).map_err(|()| "the job was dropped")?;
        let _next = tokio::time::timeout(HANG, pool.ticket(WorkClass::Background).wait()).await??;
        assert_eq!(Arc::strong_count(&guard), 1);
        Ok(())
    }

    #[tokio::test]
    async fn background_runs_beside_foreground_only_in_its_own_slot() -> TestResult {
        let io_pools = Arc::new(IoPools::default());
        let background = io_pools.files().acquire(IoScope::detached(WorkClass::Background)).await?;
        let mut foreground = Vec::new();
        for _ in 0..3 {
            foreground.push(io_pools.files().acquire(IoScope::detached(WorkClass::Foreground)).await?);
        }
        let next_fg = io_pools.files().acquire(IoScope::detached(WorkClass::Foreground));
        let next_bg = io_pools.files().acquire(IoScope::detached(WorkClass::Background));
        tokio::pin!(next_fg, next_bg);
        assert!(futures::poll!(&mut next_fg).is_pending());
        assert!(futures::poll!(&mut next_bg).is_pending());
        drop(background);
        assert!(futures::poll!(&mut next_bg).is_pending(), "a free slot is not used while Foreground runs");
        foreground.pop();
        let next_fg = ends(next_fg).await??;
        assert!(futures::poll!(&mut next_bg).is_pending());
        drop((foreground, next_fg));
        let next_bg = ends(next_bg).await??;

        let mut streams = Vec::new();
        drop(next_bg);
        for _ in 0..4 {
            streams.push(io_pools.streams().acquire(IoScope::detached(WorkClass::Background)).await?);
        }
        let foreground_stream = io_pools.streams().acquire(IoScope::detached(WorkClass::Foreground)).await?;
        let extra = io_pools.streams().acquire(IoScope::detached(WorkClass::Background));
        tokio::pin!(extra);
        assert!(futures::poll!(&mut extra).is_pending());
        // Ordinary background stream waiters also exclude opportunistic probes.
        assert!(io_pools.try_probe().is_none());
        drop(foreground_stream);
        streams.pop();
        let _extra = ends(extra).await??;
        drop(streams);
        drop(_extra);
        assert!(io_pools.try_probe().is_some());
        Ok(())
    }
}
