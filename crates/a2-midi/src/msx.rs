// made in Kim.T.W. 수정일 : 2026-12-27
//! `midiload` 가 X86MSX 코어에서 빌려 쓰던 것만 옮긴 것: 일꾼 코어 틀(`Job`·`Fork`)과 롬 음원 부팅 단계.

const SC_BOOT_BLOCKS: usize = 300;
const SC_WARM_BLOCKS: usize = 130;

/// 일꾼 코어에 맡기는 일
pub trait Job: Send {
    fn run(&mut self);
}

/// 다른 코어(일꾼)와 함께 하는 일 (구조조정 P6). 껍데기가 일꾼 코어 풀로 구현해 [`Ext::fork`] 에 끼운다 — 이 크레이트는 코어도 스레드도 모른다.
/// 일을 나누든 말든 **결과는 같아야** 한다: 나뉜 두 일은 서로 다른 값만 만진다(아래 쓰는 곳이 그렇게 짠다).
pub trait Fork {
    /// `job` 은 일꾼 코어 하나에서, `main` 은 이 코어에서 **동시에** 하고 둘 다 끝나면 돌아온다. 일꾼이 없으면 차례로 한다.
    /// `slot` 은 쓰는 곳마다 정해진 칸(0 = MIDI 합성, 1 = 영상 화면 변환, 2 = MIDI 합성 둘째) — 같은 칸을 두 곳이 동시에 쓰지 않는다. 칸마다 일꾼이 쓰는 큰 스택이 따로 있다.
    /// `main` 안에서 다른 칸의 `join` 을 또 불러도 된다(겹쳐 부르기 — 칸 0 의 `main` 안에서 칸 2).
    fn join(&self, slot: usize, job: &mut (dyn FnMut() + Send), main: &mut dyn FnMut());
    /// 칸 `slot` 이 정말 일꾼에게 일을 넘길 수 있나 (큰 스택을 못 잡은 칸은 거짓 — 그 칸의 `join` 은 이 코어에서 차례로 할 뿐). 기본 참
    fn has_slot(&self, _slot: usize) -> bool {
        true
    }
    /// 지금 한꺼번에 일할 수 있는 코어 수(이 코어 포함). 기본 1 = 혼자
    fn lanes(&self) -> usize {
        1
    }
    /// 음원 한 대 안을 표본마다 둘로 나눌 짝 도우미를 남는 일꾼에 맡긴다 (SC-8850 의 XP 두 칩 — [`crate::gs::GsSynth::par`]).
    /// 도우미는 렌더하는 동안 붙어 기다리며 코어 하나를 잡으므로 일꾼이 남을 때만 부른다. 맡겼으면 `true`. 앞 도우미가 아직 안 나갔으면 `false`. 기본 거짓(혼자)
    fn pair_open(&self) -> bool {
        false
    }
    /// 렌더를 맡은 쪽이 아직 시작도 못 했으면(도우미가 일꾼을 쥐어 못 잡혔을 수 있음) 도우미를 놓아 준다. 기다리지 않는다
    fn pair_rescue(&self) {}
    /// 짝을 닫고 도우미가 나갈 때까지 거둔다 (기다려도 되는 때만 — 되찾기·못 맡겼을 때)
    fn pair_close(&self) {}
    /// `jobs` 를 코어 여럿에 나눠 하나씩 **모두** 돌리고 다 끝나면 돌아온다 (순서·코어는 정해지지 않음 — 서로 다른 값만 만지는 일이어야 한다).
    /// 일꾼의 작은 스택에서 돌 수 있으니 일 하나가 스택을 많이 쓰면 안 된다. 기본은 이 코어에서 차례로
    fn par(&self, jobs: &mut [&mut (dyn FnMut() + Send)]) {
        for j in jobs.iter_mut() {
            j();
        }
    }
    /// 시간 재기 표시 (껍데기 시험판이 늦은 프레임을 나눠 잼): 1 = 소리 섞기 시작, 2 = MIDI 합성 끝(함께 하기 끝), 3 = 소리 섞기 끝. 기본은 아무것도 안 함
    fn mark(&self, _at: u8) {}
    /// **기다리지 않고** `job` 을 일꾼 코어 하나에 맡겨 두고 바로 돌아온다 (MSX 보호: MIDI 음원 계산이 늦어도 MSX 프레임이 기다리지 않게).
    /// 맡겼으면 `true` — 그 뒤 [`Fork::poll`] 이 `true` 를 주거나 [`Fork::cancel`] 이 돌아오기 전에는 `job` 을 옮기거나 만지지 않는다(그동안 `job` 안의 값은 일꾼 것).
    /// 일꾼이 없거나 칸이 차서 못 맡기면 `false`(기본) — 부른 쪽이 옛 길(`join`)로 한다.
    fn spawn(&self, _slot: usize, _job: &mut dyn Job) -> bool {
        false
    }
    /// 맡겨 둔 일(`spawn`)이 끝났나: 끝났으면 `true` 이고 칸이 비었다(다시 맡겨도 됨). 맡긴 일이 없어도 `true`. 기다리지 않는다
    fn poll(&self, _slot: usize) -> bool {
        true
    }
    /// 맡겨 둔 일을 거둔다: 안 잡힌 일은 돌리지 않고 비우고, 하는 중이면 끝나기를 **기다린** 뒤 비운다. 그 일이 실제로 돌았으면 `true`.
    /// 롬을 바꾸거나 설정을 적용하거나 끝낼 때처럼 기다려도 되는 때만 부른다
    fn cancel(&self, _slot: usize) -> bool {
        true
    }
    /// 단조 증가하는 시계 (껍데기 TSC) — MIDI 음원 계산이 프레임 예산의 얼마를 쓰는지 재는 데 쓴다. 0 이면 못 잼(기본)
    fn clock(&self) -> u64 {
        0
    }
    /// [`Fork::clock`] 의 초당 눈금 수 (못 재면 0)
    fn clock_hz(&self) -> u64 {
        0
    }
    /// 일꾼에서 읽을 수 있는 [`Fork::clock`] (맡긴 일이 조각마다 걸린 시간을 잰다). `None` = 못 잼(기본)
    fn clock_fn(&self) -> Option<fn() -> u64> {
        None
    }
    /// 짝 도우미([`Fork::pair_open`])로 지금 붙어 기다리는 일꾼 수 (진단 — 기본 0)
    fn pair_helpers(&self) -> usize {
        0
    }
}

/// SC-55 가 켜진 뒤 롬 부팅(300 덩이) → GS 리셋 → 처리(130 덩이)의 한 단계
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootOp {
    /// 512 표본을 렌더
    Render,
    /// GS 리셋 SysEx 를 보냄
    Reset,
}

/// SC-55 롬 부팅·GS 리셋 처리를 덩이 단위로 나눠 돌리는 진행자: 한꺼번에 돌린 것(`enable_sc55`)과 단계 순서가 똑같다.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sc55Boot {
    i: usize,
}

impl Sc55Boot {
    /// 전체 단계 수 (렌더 300 + 리셋 1 + 렌더 130)
    pub const TOTAL: usize = SC_BOOT_BLOCKS + 1 + SC_WARM_BLOCKS;

    pub fn new() -> Self {
        Self { i: 0 }
    }

    /// 지금까지 끝낸 단계 수
    pub fn done(&self) -> usize {
        self.i
    }

    /// `i` 번째 단계가 무엇인가 (범위 밖이면 `None`)
    pub fn op_at(i: usize) -> Option<BootOp> {
        match i {
            _ if i < SC_BOOT_BLOCKS => Some(BootOp::Render),
            _ if i == SC_BOOT_BLOCKS => Some(BootOp::Reset),
            _ if i < Self::TOTAL => Some(BootOp::Render),
            _ => None,
        }
    }

    /// 다음 단계부터 최대 `max` 개를 `f` 로 돌린다. 모두 끝났으면 true
    pub fn step_with(&mut self, max: usize, f: &mut dyn FnMut(BootOp)) -> bool {
        let mut k = 0;
        while k < max
            && let Some(op) = Self::op_at(self.i)
        {
            f(op);
            self.i += 1;
            k += 1;
        }
        self.i >= Self::TOTAL
    }

    /// 다음 단계부터 최대 `max` 개를 실제 SC-55 로 돌린다. 모두 끝났으면 true
    pub fn step(&mut self, s: &mut dyn crate::gs::GsSynth, max: usize) -> bool {
        let (mut l, mut r) = ([0i32; 512], [0i32; 512]);
        self.step_with(max, &mut |op| match op {
            BootOp::Render => s.render(&mut l, &mut r),
            BootOp::Reset => s.reset(),
        })
    }
}
