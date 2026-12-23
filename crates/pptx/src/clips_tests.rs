//! Videos and sounds, against markup that PowerPoint wrote.

use std::collections::BTreeMap;
use std::sync::Arc;

use ed_model::doc::Media;
use ed_model::history::Document;
use ed_model::slide_ops::SlideOp;
use ed_model::slides::*;

use super::*;

const SLIDE: &str = "/ppt/slides/slide1.xml";
const PLAYER: &str = r#"<p:video><p:cMediaNode vol="80000"><p:cTn id="7" fill="hold" display="0"><p:stCondLst><p:cond delay="indefinite"/></p:stCondLst></p:cTn><p:tgtEl><p:spTgt spid="9"/></p:tgtEl></p:cMediaNode></p:video>"#;

/// The `p:nvPr` of a video with its ends cut off.
const NV: &str = r#"<p:nvPr><a:videoFile r:link="rId2"/><p:extLst><p:ext uri="{DAA4B4D4-6D71-4841-9C94-3DE7FCFB9230}"><p14:media xmlns:p14="http://schemas.microsoft.com/office/powerpoint/2010/main" r:embed="rId1"><p14:trim st="1000" end="1250.6"/><p14:fade in="500" out="750"/><p14:bmkLst><p14:bmk name="B" time="1"/></p14:bmkLst></p14:media></p:ext><p:ext uri="{X}"/></p:extLst></p:nvPr>"#;

fn read_nv(element: &str) -> Option<Clip> {
    let theme = Default::default();
    let slides = HashMap::new();
    let link = |id: &str, target: &str| ed_opc::Relationship {
        id: id.into(),
        rel_type: "video".into(),
        target: target.into(),
        external: true,
    };
    let rels = [link("rId2", "NULL"), link("rId3", "file:///C:\\a%20b.mp4")];
    let ctx = Ctx {
        theme: &theme,
        map: Default::default(),
        rels: &rels,
        part: SLIDE,
        slides: &slides,
    };
    read(element, &ctx, &|id| {
        (id == "rId1").then(|| "/ppt/media/media1.mp4".to_string())
    })
}

fn video() -> Clip {
    Clip::new(false, ClipSource::Inside("/ppt/media/media1.mp4".into()))
}

#[test]
fn a_cut_video_is_read_and_written() {
    let clip = read_nv(NV).unwrap();
    let want = Clip {
        cut: [1000, 1251],
        fade: [500, 750],
        ..video()
    };
    assert_eq!(clip, want);
    let ids = ["rId2".to_string(), "rId1".to_string()];
    let same = write(NV, &clip, &ids).unwrap();
    assert_eq!(same, NV.replace("1250.6", "1251"));
    let plain = write("<p:nvPr/>", &video(), &ids).unwrap();
    assert_eq!(read_nv(&plain), Some(video()));
    let linked = plain.replace("r:embed=\"rId1\"", "r:link=\"rId3\"");
    let source = read_nv(&linked).unwrap().source;
    assert_eq!(source, ClipSource::Linked("C:\\a b.mp4".into()));
    assert_eq!(read_nv("<p:nvPr/>"), None);
}

#[test]
fn how_a_clip_plays_is_in_the_timing() {
    let none = HashSet::new();
    let new = write_timing(String::new(), &[(9, &video())], &none).unwrap();
    assert!(
        new.contains(&PLAYER.replace("id=\"7\"", "id=\"2\"")),
        "{new}"
    );
    let ids = HashMap::from([(9, ShapeId(3))]);
    let how = read_timing(&new, &ids);
    assert_eq!(played(&video(), &how[&ShapeId(3)]), video());
    let same = write_timing(new.clone(), &[(9, &video())], &none).unwrap();
    assert_eq!(same, new);

    let sound = Clip {
        sound: true,
        volume: 25_000,
        mute: true,
        repeat: true,
        hide: true,
        slides: ALL_SLIDES,
        ..video()
    };
    let two = write_timing(new, &[(9, &video()), (12, &sound)], &none).unwrap();
    let ids = HashMap::from([(9, ShapeId(3)), (12, ShapeId(4))]);
    let how = read_timing(&two, &ids);
    assert_eq!(played(&sound, &how[&ShapeId(4)]), sound);
    let one = write_timing(two, &[(12, &sound)], &HashSet::from([9])).unwrap();
    assert_eq!(read_timing(&one, &ids).len(), 1);
    let gone = write_timing(one, &[], &HashSet::from([9, 12])).unwrap();
    assert_eq!(gone, "");
}

/// A slide with a video and a sound survives saving.
#[test]
fn clips_come_back_from_a_saved_file() {
    let (mut pres, file) = crate::blank().unwrap();
    let mut media = BTreeMap::new();
    for (key, kind) in [
        ("/ppt/media/film.mp4", "video/mp4"),
        ("/ppt/media/ding.wav", "audio/x-wav"),
        ("/ppt/media/poster.png", "image/png"),
    ] {
        let bytes = Arc::from(key.as_bytes());
        let content_type = kind.to_string();
        media.insert(
            key.to_string(),
            Media {
                content_type,
                bytes,
            },
        );
    }
    pres.media.extend(media);
    let slide = pres.slide_ids()[0];
    let film = Clip {
        full_screen: true,
        cut: [10, 0],
        ..Clip::new(false, ClipSource::Inside("/ppt/media/film.mp4".into()))
    };
    let ding = Clip {
        repeat: true,
        ..Clip::new(true, ClipSource::Inside("/ppt/media/ding.wav".into()))
    };
    let mut ids = Vec::new();
    for clip in [&film, &ding] {
        let picture = Picture {
            media: "/ppt/media/poster.png".into(),
            crop: Crop::default(),
            clip: Some(Arc::new(clip.clone())),
        };
        let mut shape = Shape::new(ShapeId(0), "Clip", ShapeKind::Picture(picture));
        pres.renew_shape_ids(&mut shape);
        shape.transform = Some(Transform {
            width: 914_400,
            height: 914_400,
            ..Transform::default()
        });
        ids.push(shape.id);
        let index = pres.slide(slide).unwrap().shapes.len();
        let shape = Box::new(shape);
        let op = SlideOp::InsertShape {
            slide,
            index,
            shape,
        };
        pres.apply(&op).unwrap();
    }
    let s = pres.slide(slide).unwrap();
    let mut animations = s.with_clip_start(ids[0], ClipStart::Alone, 6000);
    animations.push(Animation::pause(ids[0]));
    pres.apply(&SlideOp::SetAnimations { slide, animations })
        .unwrap();

    let saved = file.save(&pres).unwrap();
    let (back, again) = crate::open(&saved).unwrap();
    let s = back.slide(back.slide_ids()[0]).unwrap();
    let clips: Vec<(ShapeId, &Clip)> = s
        .shapes
        .iter()
        .filter_map(|s| Some((s.id, s.clip()?)))
        .collect();
    assert_eq!(clips.len(), 2);
    assert_eq!((clips[0].1, clips[1].1), (&film, &ding));
    assert_eq!(s.clip_start(clips[0].0), ClipStart::Alone);
    assert_eq!(s.clip_start(clips[1].0), ClipStart::Clicked);
    let calls: Vec<_> = s.animations.iter().map(Animation::call).collect();
    assert_eq!(calls, [Some(ClipCall::Play(0)), Some(ClipCall::Toggle)]);
    assert_eq!(s.animations[1].trigger, Some(clips[0].0));
    assert!(back.media.contains_key("/ppt/media/film.mp4"));
    assert!(s.shapes.iter().all(|s| s.link.is_none()));
    // Nothing changed, nothing written.
    let package = |bytes: &[u8]| {
        let p = ed_opc::Package::open(bytes).unwrap();
        String::from_utf8(p.part(SLIDE).unwrap().to_vec()).unwrap()
    };
    assert_eq!(package(&again.save(&back).unwrap()), package(&saved));
}

proptest::proptest! {
    #[test]
    fn any_text_is_read_without_panic(text in ".{0,200}", at in 0usize..600) {
        let _ = read_nv(&text);
        let _ = read_timing(&text, &HashMap::new());
        let cut: String = NV.chars().take(at).collect();
        let _ = read_nv(&cut);
        let _ = write(&cut, &video(), &["a".into(), "b".into()]);
        let damaged = format!("{}{text}</p:timing>", PLAYER.chars().take(at).collect::<String>());
        let _ = write_timing(damaged, &[(9, &video())], &HashSet::from([4]));
    }
}
