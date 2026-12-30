use super::{Result, graph, node, plugin, sound};
use crate::tree::Decoder;
/// CAkEffectSlots__SetInitialValues and CAkBus__SetInitialMetadataParams
fn slots(d: &mut Decoder, metadata: bool) -> Result {
    let n = d.u8("uNumFx")?;
    if n > 0 && !metadata {
        d.u8(if d.v() <= 145 {
            "bitsFXBypass"
        } else {
            "bBypassAll"
        })?;
    }
    d.list("pFXChunk", "uNumFx", n, |d| {
        d.u8("uFXIndex")?;
        d.id("fxID")?;
        if metadata || d.v() <= 145 {
            d.u8("bIsShareSet")?;
            if !metadata {
                d.u8("_bIsRendered")?;
            }
        } else {
            d.u8("bitVector")?;
        }
        Ok(())
    })
}
/// CAkBus__SetInitialParams
fn bus_params(d: &mut Decoder) -> Result {
    node::prop_bundle(d)?;
    if d.v() > 122 {
        node::positioning(d)?;
        node::aux_params(d)?;
    } else {
        d.u8("byBitVector")?;
    }
    d.u8("byBitVector")?;
    d.u16("u16MaxNumInstance")?;
    d.u32("uChannelConfig")?;
    d.u8("byBitVector")?;
    Ok(())
}
/// CAkBus__SetInitialValues
pub(super) fn bus(d: &mut Decoder) -> Result {
    d.node("BusInitialValues", |d| {
        if d.id("OverrideBusId")? == 0 && d.v() > 126 {
            d.id("idDeviceShareset")?;
        }
        d.node("BusInitialParams", bus_params)?;
        d.s32("RecoveryTime")?;
        d.f32("fMaxDuckVolume")?;
        let n = d.u32("ulDucks")?;
        d.list("ToDuckList", "ulDucks", n, |d| {
            d.id("BusID")?;
            d.f32("DuckVolume")?;
            d.s32("FadeOutTime")?;
            d.s32("FadeInTime")?;
            d.u8("eFadeCurve")?;
            d.u8("TargetProp")?;
            Ok(())
        })?;
        d.node("BusInitialFxParams", |d| {
            slots(d, false)?;
            if d.v() <= 145 {
                d.id("fxID_0")?;
                d.u8("bIsShareSet_0")?;
            }
            Ok(())
        })?;
        if d.v() <= 145 {
            d.u8("bOverrideAttachmentParams")?;
        }
        if d.v() > 136 {
            slots(d, true)?;
        }
        node::rtpc(d)?;
        node::state_chunk(d)?;
        if d.v() <= 126 && d.ctx.feedback {
            d.node("FeedbackInfo", |d| d.id("BusId").map(drop))?;
        }
        Ok(())
    })
}
/// CAkFeedbackNode__SetInitialValues
pub(super) fn feedback(d: &mut Decoder) -> Result {
    d.node("FeedbackInitialValues", |d| {
        let n = d.u32("numSources")?;
        d.list("pSource", "numSources", n, |d| {
            d.u16("CompanyID")?;
            d.u16("DeviceID")?;
            d.f32("fVolumeOffset")?;
            sound::load_source(d)
        })?;
        node::node_base_params(d)
    })
}
/// CAkFxBase__SetInitialValues
pub(super) fn base(d: &mut Decoder) -> Result {
    d.node("FxBaseInitialValues", |d| {
        let id = d.u32("fxID")?;
        plugin::params(d, id, "pParamBlock")?;
        let n = d.u8("uNumBankData")?;
        d.list("media", "uNumBankData", n, |d| {
            d.u8("index")?;
            d.id("sourceId")?;
            Ok(())
        })?;
        node::rtpc(d)?;
        if d.v() <= 126 {
            if d.v() > 122 {
                d.u8("_unused")?;
                d.u8("_unused")?;
            }
            let n = d.u16("ulNumInit")?;
            d.list("rtpcinit", "ulNumInit", n, |d| {
                if d.v() <= 113 {
                    d.u8("ParamID")?;
                } else {
                    d.var("ParamID")?;
                }
                d.f32("fInitValue").map(drop)
            })
        } else {
            node::state_chunk(d)?;
            let n = d.u16("numValues")?;
            d.list("propertyValues", "numValues", n, |d| {
                d.var("propertyId")?;
                d.u8("rtpcAccum")?;
                d.f32("fValue")?;
                Ok(())
            })
        }
    })
}
/// CAkAudioDevice__SetInitialValues
pub(super) fn device(d: &mut Decoder) -> Result {
    if d.v() <= 136 {
        return base(d);
    }
    d.node("AudioDeviceInitialValues", |d| {
        base(d)?;
        slots(d, false)
    })
}
/// CAkModulator__SetInitialValues
pub(super) fn modulator(d: &mut Decoder) -> Result {
    d.node("ModulatorInitialValues", |d| {
        node::prop_bundle(d)?;
        node::ranged_bundle(d)?;
        node::rtpc(d)
    })
}
/// CAkSidechainMixIndexable__SetInitialValues
pub(super) fn sidechain(d: &mut Decoder) -> Result {
    d.node("SidechainMixInitialValues", |d| {
        d.id("uId")?;
        d.u32("channelCfg")?;
        Ok(())
    })
}
/// CAkAttenuation__SetInitialValues
pub(super) fn attenuation(d: &mut Decoder) -> Result {
    const CURVES: [&str; 24] = [
        "curveToUse[0]",
        "curveToUse[1]",
        "curveToUse[2]",
        "curveToUse[3]",
        "curveToUse[4]",
        "curveToUse[5]",
        "curveToUse[6]",
        "curveToUse[7]",
        "curveToUse[8]",
        "curveToUse[9]",
        "curveToUse[10]",
        "curveToUse[11]",
        "curveToUse[12]",
        "curveToUse[13]",
        "curveToUse[14]",
        "curveToUse[15]",
        "curveToUse[16]",
        "curveToUse[17]",
        "curveToUse[18]",
        "curveToUse[19]",
        "curveToUse[20]",
        "curveToUse[21]",
        "curveToUse[22]",
        "curveToUse[23]",
    ];
    d.node("AttenuationInitialValues", |d| {
        if d.v() > 136 {
            d.u8("bIsHeightSpreadEnabled")?;
        }
        if d.u8("bIsConeEnabled")? & 1 != 0 {
            d.node("ConeParams", |d| {
                d.f32("fInsideDegrees")?;
                d.f32("fOutsideDegrees")?;
                d.f32("fOutsideVolume")?;
                d.f32("LoPass")?;
                d.f32("HiPass")?;
                Ok(())
            })?;
        }
        let count = match d.v() {
            ..=141 => 7,
            142..=154 => 19,
            _ => 24,
        };
        for name in &CURVES[..count] {
            d.s8(name)?;
        }
        let n = d.u8("NumCurves")?;
        d.list("curves", "NumCurves", n, |d| {
            d.u8("eScaling")?;
            let n = d.u16("ulSize")?;
            graph(d, "pRTPCMgr", "ulSize", n)
        })?;
        node::rtpc(d)
    })
}
