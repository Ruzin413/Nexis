//! Sounds of transitions.

use std::sync::Arc;

use ed_model::doc::Media;
use ed_model::history::Document;
use ed_model::slide_ops::SlideOp;
use ed_model::slides::*;

use super::{read_sound, read_transition, sound_xml, transition_xml};
use crate::look_tests::check_package;

/// Written by PowerPoint.
const LOOPED: &str = r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice xmlns:p14="http://schemas.microsoft.com/office/powerpoint/2010/main" Requires="p14"><p:transition spd="slow" p14:dur="2000" advClick="0" advTm="2000"><p:cut/><p:sndAc><p:stSnd loop="1"><p:snd r:embed="rId2" name="ding.wav"/></p:stSnd></p:sndAc></p:transition></mc:Choice><mc:Fallback><p:transition spd="slow" advClick="0" advTm="2000"><p:cut/><p:sndAc><p:stSnd loop="1"><p:snd r:embed="rId2" name="ding.wav"/></p:stSnd></p:sndAc></p:transition></mc:Fallback></mc:AlternateContent>"#;

fn ding(repeat: bool) -> TransitionSound {
    TransitionSound::Play {
        name: "ding.wav".into(),
        media: "/ppt/media/audio1.wav".into(),
        repeat,
    }
}

#[test]
fn the_sound_powerpoint_writes_is_read_and_written_the_same() {
    let media = |id: &str| (id == "rId2").then(|| "/ppt/media/audio1.wav".to_string());
    assert_eq!(read_sound(LOOPED, &media), Some(ding(true)));
    let mut t = read_transition(LOOPED).unwrap();
    // The effect alone does not know of it.
    let TransitionKind::Other { raw, .. } = &t.kind else {
        panic!("{t:?}");
    };
    assert!(!raw.contains("snd"));
    t.sound = Some(ding(true));
    let sound = sound_xml(&ding(true), |_| "rId2".into());
    assert_eq!(transition_xml(&t, &sound).unwrap(), LOOPED);
    let stop = LOOPED.replace(&sound, "<p:sndAc><p:endSnd/></p:sndAc>");
    assert_eq!(read_sound(&stop, &media), Some(TransitionSound::Stop));
    // One whose file is not there.
    assert_eq!(read_sound(LOOPED, &|_: &str| None), None);
}

#[test]
fn a_sound_is_kept_with_its_file() {
    let (mut p, file) = crate::blank().unwrap();
    let slide = p.slide_ids()[0];
    let set = |sound| SlideOp::SetTransition {
        slide,
        transition: Some(Transition {
            sound,
            ..Transition::new(TransitionKind::Push(MoveDirection::Left))
        }),
    };
    let plain = file.save(&p).unwrap();
    // Not without its bytes.
    assert!(p.apply(&set(Some(ding(false)))).is_err());
    p.media.insert(
        "/ppt/media/audio1.wav".into(),
        Media {
            content_type: "audio/x-wav".into(),
            bytes: Arc::from(&b"RIFF"[..]),
        },
    );
    let undo = p.apply(&set(Some(ding(false)))).unwrap();
    let redo = p.apply(&undo).unwrap();
    // Undone, the sound stays only for doing it again: no file gets it.
    assert_eq!(file.save(&p).unwrap(), plain);
    p.apply(&redo).unwrap();
    let bytes = file.save(&p).unwrap();
    check_package(&bytes);
    let (mut q, again) = crate::open(&bytes).unwrap();
    let slide = q.slide_ids()[0];
    let t = q.slide(slide).unwrap().transition.clone().unwrap();
    assert_eq!(t.sound, Some(ding(false)));
    assert_eq!(&*q.media["/ppt/media/audio1.wav"].bytes, b"RIFF");
    assert_eq!(again.save(&q).unwrap(), bytes);
    // A copy of the slide, which has a part of its own.
    let op = q.duplicate_slide(slide).unwrap();
    q.apply(&op).unwrap();
    let (r, _) = crate::open(&again.save(&q).unwrap()).unwrap();
    for id in r.slide_ids() {
        let t = r.slide(*id).unwrap().transition.as_ref().unwrap();
        assert_eq!(t.sound, Some(ding(false)));
    }
}
