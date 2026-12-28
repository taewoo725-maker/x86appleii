// made in Kim.T.W. 수정일 : 2026-12-28
//! 옮긴 창을 PC 에서 그려 본다: `A2_PREVIEW=<폴더> cargo test -p a2-midiwin --test preview`

use a2_midi::mididev::{MDK_GM, MDK_MT32, MDP_ANY, MIDI_DEV_MAX};
use a2_midiwin::midistat::Level;
use a2_midiwin::overlay::Canvas;
use a2_midiwin::propwin::{Buf, PropWin, Props, Tab, Txt};
use a2_midiwin::shim::msx::MidiFx;
use a2_midiwin::{font, sndsw, uifont};

fn fonts() {
    let store = Box::leak(vec![0u8; uifont::need()].into_boxed_slice());
    uifont::install(Box::leak(Box::new(uifont::unpack(store).unwrap())));
}

fn save(name: &str, buf: &[u32], w: u32, h: u32) {
    let Ok(dir) = std::env::var("A2_PREVIEW") else { return };
    let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
    for v in buf {
        out.extend_from_slice(&[(*v >> 16) as u8, (*v >> 8) as u8, *v as u8]);
    }
    std::fs::write(format!("{dir}/{name}.ppm"), out).unwrap();
}

fn props() -> Props {
    Props {
        v9990: false,
        vdp_kind: 0,
        v9968_fast: true,
        vid_sharp: true,
        vdp_own: 3,
        speed: 100,
        speed_max: false,
        slot_expand: 0,
        slot_keep: 0,
        slot_cells: [0; 2],
        slot_lock: 0,
        fw_switch: false,
        auto_ctrl: true,
        boot_ctrl: false,
        disk_accel: true,
        icons: a2_midiwin::status::IconsMode::On,
        r800: false,
        r800_pct: 100,
        vdp_timing: true,
        shot_full: true,
        spr_hide: false,
        spr_nolimit: false,
        vid: a2_midiwin::fx::Video::default(),
        snd: [sndsw::CellView {
            st: 1,
            on: false,
            present: true,
        }; sndsw::N],
        engine: [0; 2],
        video_out: 0,
        video_outs: 2,
        audio_out: 3,
        volume: 70,
        stereo: true,
        midi_synth: 1,
        resume1: true,
        resume2: false,
        midi_devs: [MDK_GM, MDK_MT32, 0, 0],
        midi_plug: 0,
        midi_rx: [0xFFFF; MIDI_DEV_MAX],
        midi_port: [MDP_ANY; MIDI_DEV_MAX],
        midi_jacks: 0b001,
        midi_hw: false,
        midi_pack: false,
        midi_jack_on: 7,
        midi_rom: [Buf::new(); MIDI_DEV_MAX],
        midi_stat: [Txt::new(); MIDI_DEV_MAX],
        midi_bad: 0,
        midi_opt: [0; MIDI_DEV_MAX],
        midi_workers: 3,
        midi_gs_set: 0,
        midi_vol: [100; MIDI_DEV_MAX],
        midi_pan: [0; MIDI_DEV_MAX],
        midi_mute: 0,
        midi_lvl: [0; MIDI_DEV_MAX],
        midi_lv: [Level::Ok; MIDI_DEV_MAX],
        midi_sub: 0,
        fx: MidiFx::DEFAULT,
        midi_in: false,
        midi_in_port: 0,
        midi_in_dev: false,
        audio_has: 0b011,
        audio_now: 1,
        audio_usb: Txt::new(),
    }
}

#[test]
fn midi_settings() {
    fonts();
    let mut p = props();
    p.midi_rom[0].set("GeneralUser GS.sf2");
    p.midi_rom[1].set("MT-32 (v2.07)");
    p.midi_rx[1] = 0x03FE;
    p.midi_vol = [100, 80, 100, 100];
    p.midi_lvl = [12000, 9000, 0, 0];
    p.midi_stat[0].set("정상");
    p.midi_stat[1].set("롬 확인됨");
    let mut win = PropWin::new(Tab::Midi);
    let mut buf = vec![0u32; 1280 * 800];
    let mut c = Canvas { buf: &mut buf, w: 1280, h: 800, bgr: true };
    win.draw(&mut c, &font::SMALL, 1, &p, "Apple //e Enhanced", "");
    save("midi_settings", &buf, 1280, 800);
}

#[test]
fn midi_mixer() {
    use a2_midi::mididev::MidiBus;
    use a2_midiwin::midimix::{DevSound, MidiMixWin, MmEnv};
    fonts();
    let mut bus: Box<MidiBus> = unsafe { Box::new_zeroed().assume_init() };
    bus.plug(MDK_GM, 0);
    bus.plug(MDK_MT32, 0);
    let mut m = Box::new(MidiMixWin::new());
    m.open(&bus);
    let mut sound = [DevSound::None; MIDI_DEV_MAX];
    (sound[0], sound[1]) = (DevSound::Sf2, DevSound::Mt32);
    let env = MmEnv { sound, sf: "GeneralUser GS.sf2", usb_ok: false, recording: false, now: 0 };
    let mut buf = vec![0u32; 1280 * 800];
    let mut c = Canvas { buf: &mut buf, w: 1280, h: 800, bgr: true };
    m.draw(&mut c, &font::SMALL, 1, &bus, &env, "");
    save("midi_mixer", &buf, 1280, 800);
}

#[test]
fn song_picker() {
    use a2_midiwin::browse::{Cell, Kind, View};
    use a2_midiwin::{browse_ui, midilist};
    fonts();
    let mut buf = vec![0u32; 1280 * 800];
    let mut c = Canvas { buf: &mut buf, w: 1280, h: 800, bgr: true };
    let names = ["..", "Opening.mid", "Town.mid", "Battle.mid", "Field.mid", "Ending.mid", "Shop.mid", "Boss.mid"];
    let v = View { kind: Kind::Mid, drive: "Drive 1 (boot)", path: "Storage Device > MIDI", rows: names.len(), count: names.len() - 1, sel: 3, top: 0, in_arc: false, error: false, name: "Battle.mid", cascade: true, loading: false, dim: true, side: None };
    browse_ui::draw(&mut c, &v, &|i| Cell { name: names[i], dir: i == 0, size: 24 << 10, kind: if matches!(i, 1 | 2 | 4) { browse_ui::MID_MARK } else { "" }, sys: "", cap: "" });
    let mut l = midilist::Playlist::new(Box::leak(vec![0u8; 1000].into_boxed_slice()));
    for n in ["Opening.mid", "Town.mid", "Battle.mid", "Field.mid", "Ending.mid"] {
        l.add(n, 1, |_| true);
    }
    l.sel = 2;
    l.toggle(3);
    l.toggle(4);
    let win = browse_ui::mid_win(c.w, c.h);
    midilist::draw(&mut c, &l, win, true, Some(2));
    save("song_picker", &buf, 1280, 800);
}

#[test]
fn sound_mixer() {
    use a2_midiwin::mixwin::MixerWin;
    use a2_midiwin::shim::mix::Mixer;
    fonts();
    let mut buf = vec![0u32; 1280 * 800];
    let mut c = Canvas { buf: &mut buf, w: 1280, h: 800, bgr: true };
    let mut w = MixerWin::new(|_| true);
    w.draw(&mut c, &font::SMALL, 1, &Mixer::defaults(), "");
    save("sound_mixer", &buf, 1280, 800);
}
