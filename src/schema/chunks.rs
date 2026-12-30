use super::{EditError, Result, graph};
use crate::tree::{Body, Ctx, DecodeError, Decoder, Node};

#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub tag: [u8; 4],
    pub root: Node,
}
impl Section {
    pub fn decode(ctx: &Ctx, tag: [u8; 4], data: &[u8]) -> std::result::Result<Self, DecodeError> {
        let (children, _, err) = Decoder::run(ctx, data, |d| {
            match &tag {
                b"STID" => strings(d)?,
                b"ENVS" => env(d)?,
                b"STMG" => settings(d)?,
                b"PLAT" => string(d, "pCustomPlatformName")?,
                b"INIT" => plugins(d)?,
                _ => return d.fail("tag", "unsupported section"),
            }
            if d.remaining() > 0 {
                d.bytes("padding", d.remaining())?;
            }
            Ok(())
        });
        if let Some(e) = err {
            return Err(e);
        }
        Ok(Self {
            tag,
            root: Node {
                name: "",
                body: Body::Object(children),
            },
        })
    }
    pub fn encode(&mut self, ctx: &Ctx) -> std::result::Result<Vec<u8>, EditError> {
        let out = self.root.encode(ctx.endian)?;
        if Self::decode(ctx, self.tag, &out).as_ref() != Ok(self) {
            return Err(EditError::Inconsistent);
        }
        Ok(out)
    }
}
fn string(d: &mut Decoder, name: &'static str) -> Result {
    if d.v() > 136 {
        return d.stz(name);
    }
    let n = d.u32("uStringSize")?;
    d.sized("string", "uStringSize", n, |d, n| d.bytes(name, n))
}
/// CAkBankMgr__ProcessPluginChunk
fn plugins(d: &mut Decoder) -> Result {
    let n = d.u32("count")?;
    d.list("pAKPluginList", "count", n, |d| {
        d.u32("ulPluginID")?;
        string(d, "pDLLName")
    })
}
/// CAkBankMgr__ProcessStringMappingChunk
fn strings(d: &mut Decoder) -> Result {
    d.u32("uiType")?;
    let n = d.u32("uiSize")?;
    d.list("BankIDToFileName", "uiSize", n, |d| {
        d.id("bankID")?;
        let n = d.u8("stringsize")?;
        d.sized("string", "stringsize", n, |d, n| d.bytes("FileName", n))
    })
}
/// CAkBankMgr__ProcessEnvSettingsChunk
fn env(d: &mut Decoder) -> Result {
    if d.v() > 154 {
        return d.id("attenuationID").map(drop);
    }
    d.list(
        "ConversionTable",
        "",
        if d.v() <= 150 { 6 } else { 12 },
        |d| {
            d.u8("bCurveEnabled")?;
            d.u8("eCurveScaling")?;
            let n = d.u16("ulCurveSize")?;
            graph(d, "aPoints", "ulCurveSize", n)
        },
    )
}
/// CAkBankMgr__ProcessGlobalSettingsChunk
fn settings(d: &mut Decoder) -> Result {
    if d.v() > 140 {
        d.u16("uFilterBehavior")?;
    }
    d.f32("fVolumeThreshold")?;
    d.u16("maxNumVoicesLimitInternal")?;
    if d.v() > 126 {
        d.u16("maxNumDangerousVirtVoicesLimitInternal")?;
    }
    if d.v() > 154 {
        d.f32("fHSFEmphasis")?;
    }
    let n = d.u32("ulNumStateGroups")?;
    d.list("StateGroups", "ulNumStateGroups", n, |d| {
        d.id("ulStateGroupID")?;
        d.u32("DefaultTransitionTime")?;
        let n = d.u32("ulNumTransitions")?;
        d.list("mapTransitions", "ulNumTransitions", n, |d| {
            d.id("StateFrom")?;
            d.id("StateTo")?;
            d.u32("TransitionTime")?;
            Ok(())
        })
    })?;
    let n = d.u32("ulNumSwitchGroups")?;
    d.list("pItems", "ulNumSwitchGroups", n, |d| {
        d.id("SwitchGroupID")?;
        d.id("rtpcID")?;
        d.u8("rtpcType")?;
        let n = d.u32("ulSize")?;
        graph(d, "pSwitchMgr", "ulSize", n)
    })?;
    let n = d.u32("ulNumParams")?;
    d.list("pRTPCMgr", "ulNumParams", n, |d| {
        d.id("RTPC_ID")?;
        d.f32("fValue")?;
        d.u32("rampType")?;
        d.f32("fRampUp")?;
        d.f32("fRampDown")?;
        d.u8("eBindToBuiltInParam")?;
        Ok(())
    })?;
    if d.v() <= 118 {
        return Ok(());
    }
    let n = d.u32("ulNumTextures")?;
    d.list("acousticTextures", "ulNumTextures", n, |d| {
        d.id("ID")?;
        if d.v() <= 122 {
            d.u16("OnOffBand1")?;
            d.u16("OnOffBand2")?;
            d.u16("OnOffBand3")?;
            d.u16("FilterTypeBand1")?;
            d.u16("FilterTypeBand2")?;
            d.u16("FilterTypeBand3")?;
            d.f32("FrequencyBand1")?;
            d.f32("FrequencyBand2")?;
            d.f32("FrequencyBand3")?;
            d.f32("QFactorBand1")?;
            d.f32("QFactorBand2")?;
            d.f32("QFactorBand3")?;
            d.f32("GainBand1")?;
            d.f32("GainBand2")?;
            d.f32("GainBand3")?;
            d.f32("OutputGain")?;
        } else {
            d.f32("fAbsorptionOffset")?;
            d.f32("fAbsorptionLow")?;
            d.f32("fAbsorptionMidLow")?;
            d.f32("fAbsorptionMidHigh")?;
            d.f32("fAbsorptionHigh")?;
            d.f32("fScattering")?;
        }
        Ok(())
    })?;
    if d.v() <= 122 {
        let n = d.u32("ulNumReverberator")?;
        d.list("pObjects", "ulNumReverberator", n, |d| {
            d.id("ID")?;
            d.f32("Time")?;
            d.f32("HFRatio")?;
            d.f32("DryLevel")?;
            d.f32("WetLevel")?;
            d.f32("Spread")?;
            d.f32("Density")?;
            d.f32("Quality")?;
            d.f32("Diffusion")?;
            d.f32("Scale")?;
            Ok(())
        })?;
    }
    Ok(())
}
