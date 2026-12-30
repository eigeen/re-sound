use super::{Result, actor, graph, node, sound};
use crate::tree::Decoder;

/// CAkMusicNode__SetMusicNodeParams
fn music_node(d: &mut Decoder) -> Result {
    d.node("MusicNodeParams", |d| {
        d.u8("uFlags")?;
        node::node_base_params(d)?;
        actor::children(d)?;
        d.node("AkMeterInfo", |d| {
            d.f64("fGridPeriod")?;
            d.f64("fGridOffset")?;
            d.f32("fTempo")?;
            d.u8("uTimeSigNumBeatsBar")?;
            d.u8("uTimeSigBeatValue")?;
            Ok(())
        })?;
        d.u8("bMeterInfoFlag")?;
        let n = d.u32("NumStingers")?;
        d.list("pStingers", "NumStingers", n, |d| {
            d.id("TriggerID")?;
            d.id("SegmentID")?;
            d.u32("SyncPlayAt")?;
            d.u32("uCueFilterHash")?;
            d.s32("DontRepeatTime")?;
            d.u32("numSegmentLookAhead")?;
            Ok(())
        })
    })
}
/// CAkMusicSegment__SetInitialValues
pub(super) fn segment(d: &mut Decoder) -> Result {
    d.node("MusicSegmentInitialValues", |d| {
        music_node(d)?;
        d.f64("fDuration")?;
        let n = d.u32("ulNumMarkers")?;
        d.list("pArrayMarkers", "ulNumMarkers", n, |d| {
            d.id("id")?;
            d.f64("fPosition")?;
            if d.v() > 136 {
                return d.stz("pMarkerName");
            }
            let n = d.u32("uStringSize")?;
            if n > 0 {
                d.sized("name", "uStringSize", n, |d, n| d.bytes("pMarkerName", n))?;
            }
            Ok(())
        })
    })
}
fn fade(d: &mut Decoder) -> Result {
    d.s32("transitionTime")?;
    d.u32("eFadeCurve")?;
    d.s32("iFadeOffset")?;
    Ok(())
}
/// TrackSwitchInfo__SetSwitchParams, TrackSwitchInfo__SetTransParams
fn track_switch(d: &mut Decoder) -> Result {
    d.node("SwitchParams", |d| {
        d.u8("eGroupType")?;
        d.id("uGroupID")?;
        d.id("uDefaultSwitch")?;
        let n = d.u32("numSwitchAssoc")?;
        d.list("arSwitchAssoc", "numSwitchAssoc", n, |d| {
            d.id("ulSwitchAssoc").map(drop)
        })
    })?;
    d.node("TransParams", |d| {
        d.node("srcFadeParams", fade)?;
        d.u32("eSyncType")?;
        d.u32("uCueFilterHash")?;
        d.node("destFadeParams", fade)
    })
}
/// CAkMusicTrack__SetInitialValues
pub(super) fn track(d: &mut Decoder) -> Result {
    d.node("MusicTrackInitialValues", |d| {
        if d.v() <= 152 {
            d.u8(if d.v() <= 112 { "uOverrides" } else { "uFlags" })?;
        }
        let n = d.u32("numSources")?;
        d.list("pSource", "numSources", n, sound::load_source)?;
        if d.v() > 152 {
            d.u8("uFlags")?;
        }
        let n = d.u32("numPlaylistItem")?;
        d.list("pPlaylist", "numPlaylistItem", n, |d| {
            d.u32("trackID")?;
            d.id("sourceID")?;
            if d.v() > 150 {
                d.u32("cacheID")?;
            }
            if d.v() > 132 {
                d.id("eventID")?;
            }
            d.f64("fPlayAt")?;
            d.f64("fBeginTrimOffset")?;
            d.f64("fEndTrimOffset")?;
            d.f64("fSrcDuration")?;
            Ok(())
        })?;
        if n > 0 {
            d.u32("numSubTrack")?;
        }
        let n = d.u32("numClipAutomationItem")?;
        d.list("pItems", "numClipAutomationItem", n, |d| {
            d.u32("uClipIndex")?;
            d.u32("eAutoType")?;
            let n = d.u32("uNumPoints")?;
            graph(d, "pArrayGraphPoints", "uNumPoints", n)
        })?;
        node::node_base_params(d)?;
        if d.u8("eTrackType")? == 3 {
            track_switch(d)?;
        }
        if d.v() <= 172 {
            d.s32("iLookAheadTime")?;
        }
        Ok(())
    })
}
/// CAkMusicTransAware__SetMusicTransNodeParams
fn transitions(d: &mut Decoder) -> Result {
    d.node("MusicTransNodeParams", |d| {
        music_node(d)?;
        let n = d.u32("numRules")?;
        d.list("pRules", "numRules", n, |d| {
            for (key, item, list) in [
                ("uNumSrc", "srcID", "sources"),
                ("uNumDst", "dstID", "destinations"),
            ] {
                let n = d.u32(key)?;
                d.list(list, key, n, |d| d.id(item).map(drop))?;
            }
            d.node("AkMusicTransSrcRule", |d| {
                fade(d)?;
                d.u32("eSyncType")?;
                d.u32("uCueFilterHash")?;
                d.u8("bPlayPostExit")?;
                Ok(())
            })?;
            d.node("AkMusicTransDstRule", |d| {
                fade(d)?;
                d.u32("uCueFilterHash")?;
                d.id("uJumpToID")?;
                if d.v() > 132 {
                    d.u16("eJumpToType")?;
                }
                d.u16("eEntryType")?;
                d.u8("bPlayPreEntry")?;
                d.u8("bDestMatchSourceCueName")?;
                Ok(())
            })?;
            if d.u8("AllocTransObjectFlag")? != 0 {
                d.node("AkMusicTransitionObject", |d| {
                    d.id("segmentID")?;
                    d.node("fadeInParams", fade)?;
                    d.node("fadeOutParams", fade)?;
                    d.u8("bPlayPreEntry")?;
                    d.u8("bPlayPostExit")?;
                    Ok(())
                })?;
            }
            Ok(())
        })
    })
}
/// CAkMusicSwitchCntr__SetArguments, AkDecisionTree__SetTree.
/// Keep physical order. Only the view follows indices; fields remain editable in place.
fn decision(d: &mut Decoder) -> Result {
    let depth = d.u32("uTreeDepth")?;
    d.columns(
        "pArguments",
        "uTreeDepth",
        depth,
        &[
            (1, &|d| d.id("ulGroup").map(drop)),
            (1, &|d| d.u8("eGroupType").map(drop)),
        ],
    )?;
    let n = d.u32("uTreeDataSize")?;
    d.u8("uMode")?;
    d.sized("AkDecisionTree", "uTreeDataSize", n, |d, len| {
        let count = len / 12;
        // wwiser walks a sibling group before descending into its child groups.
        // Unreachable trailing slots are padding (consume), not additional roots.
        let mut pending = vec![(0u64, 1u64)];
        let mut child_groups = Vec::new();
        d.until("pNodes", |d| {
            let (level, left) = pending.pop().unwrap();
            let available = d.remaining() / 12;
            d.id("key")?;
            let value = d.peek_u32().unwrap_or_default() as usize;
            if level == depth || value >> 16 > available || value & 65535 > count {
                d.id("audioNodeId")?;
            } else {
                d.u16("children.uIdx")?;
                let n = d.u16("children.uCount")?;
                if n > 0 {
                    child_groups.push((level + 1, n));
                }
            }
            d.u16("uWeight")?;
            d.u16("uProbability")?;
            if left > 1 {
                pending.push((level, left - 1))
            } else {
                pending.extend(child_groups.drain(..).rev())
            }
            Ok(!pending.is_empty())
        })?;
        if d.remaining() > 0 {
            d.bytes("padding", d.remaining())?;
        }
        Ok(())
    })
}
/// CAkMusicSwitchCntr__SetInitialValues
pub(super) fn switch(d: &mut Decoder) -> Result {
    d.node("MusicSwitchCntrInitialValues", |d| {
        transitions(d)?;
        d.u8("bIsContinuePlayback")?;
        decision(d)
    })
}
/// CAkDialogueEvent__SetInitialValues
pub(super) fn dialogue(d: &mut Decoder) -> Result {
    d.node("DialogueEventInitialValues", |d| {
        d.u8("uProbability")?;
        decision(d)?;
        if d.v() > 118 {
            node::prop_bundle(d)?;
            node::ranged_bundle(d)?;
        }
        Ok(())
    })
}
/// parse_playlist_node
fn item(d: &mut Decoder, depth: usize) -> Result {
    if depth >= 32 {
        return d.fail("pPlayList", "playlist nesting limit");
    }
    d.id("SegmentID")?;
    d.id("playlistItemID")?;
    let n = d.u32("NumChildren")?;
    d.u32("eRSType")?;
    d.s16("Loop")?;
    d.s16("LoopMin")?;
    d.s16("LoopMax")?;
    d.u32("Weight")?;
    d.u16("wAvoidRepeatCount")?;
    d.u8("bIsUsingWeight")?;
    d.u8("bIsShuffle")?;
    d.list("pPlayList", "NumChildren", n, |d| item(d, depth + 1))
}
/// CAkMusicRanSeqCntr__SetInitialValues
pub(super) fn random(d: &mut Decoder) -> Result {
    d.node("MusicRanSeqCntrInitialValues", |d| {
        transitions(d)?;
        d.u32("numPlaylistItems")?;
        d.recursive_list("pPlayList", "numPlaylistItems", |d| item(d, 0))
    })
}
