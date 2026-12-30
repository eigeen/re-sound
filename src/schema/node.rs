//! CAkParameterNode：Sound、容器和音乐对象共用的部分。只移植 112 及以后的分支。
use super::Result;
use crate::tree::Decoder;

/// CAkParameterNodeBase__SetNodeBaseParams
pub(super) fn node_base_params(d: &mut Decoder) -> Result {
    let v = d.v();
    d.node("NodeBaseParams", |d| {
        fx_params(d)?;
        if v > 136 {
            metadata_params(d)?;
        }
        if v <= 145 {
            d.u8("bOverrideAttachmentParams")?;
        }
        d.id("OverrideBusId")?;
        d.id("DirectParentID")?;
        d.u8("byBitVector")?;
        d.node("NodeInitialParams", |d| {
            prop_bundle(d)?;
            ranged_bundle(d)
        })?;
        positioning(d)?;
        aux_params(d)?;
        adv_settings(d)?;
        state_chunk(d)?;
        rtpc(d)?;
        if v <= 126 && d.ctx.feedback {
            d.node("FeedbackInfo", |d| d.id("BusId").map(drop))?;
        }
        Ok(())
    })
}

/// CAkParameterNode__SetInitialFxParams
fn fx_params(d: &mut Decoder) -> Result {
    let v = d.v();
    d.node("NodeInitialFxParams", |d| {
        d.u8("bIsOverrideParentFX")?;
        let n = d.u8("uNumFx")?;
        if n == 0 {
            return Ok(());
        }
        d.u8(if v <= 145 {
            "bitsFXBypass"
        } else {
            "bBypassAll"
        })?;
        d.list("pFXChunk", "uNumFx", n, |d| {
            d.u8("uFXIndex")?;
            d.id("fxID")?;
            if v <= 145 {
                d.u8("bIsShareSet")?;
                d.u8("bIsRendered")?;
            } else {
                d.u8("bitVector")?;
            }
            Ok(())
        })
    })
}

/// CAkParameterNode__SetInitialMetadataParams
fn metadata_params(d: &mut Decoder) -> Result {
    d.node("NodeInitialMetadataParams", |d| {
        d.u8("bIsOverrideParentMetadata")?;
        let n = d.u8("uNumFx")?;
        d.list("pFXChunk", "uNumFx", n, |d| {
            d.u8("uFXIndex")?;
            d.id("fxID")?;
            d.u8("bIsShareSet")?;
            Ok(())
        })
    })
}

/// AkPropBundle_AkPropValue_unsigned_char___SetInitialParams
fn prop_bundle(d: &mut Decoder) -> Result {
    d.node("AkPropBundle<AkPropValue,unsigned char>", |d| {
        let n = d.u8("cProps")?;
        d.columns(
            "pProps",
            "cProps",
            n,
            &[
                (1, &|d| d.u8("pID").map(drop)),
                (1, &|d| d.union("pValue").map(drop)),
            ],
        )
    })
}

/// AkPropBundle_RANGED_MODIFIERS_AkPropValue__unsigned_char___SetInitialParams
fn ranged_bundle(d: &mut Decoder) -> Result {
    d.node("AkPropBundle<RANGED_MODIFIERS<AkPropValue>>", |d| {
        let n = d.u8("cProps")?;
        d.columns(
            "pProps",
            "cProps",
            n,
            &[
                (1, &|d| d.u8("pID").map(drop)),
                (2, &|d| {
                    d.union("min")?;
                    d.union("max").map(drop)
                }),
            ],
        )
    })
}

/// CAkParameterNodeBase__SetPositioningParams
fn positioning(d: &mut Decoder) -> Result {
    let v = d.v();
    d.node("PositioningParams", |d| {
        let bits = d.u8(if v <= 122 {
            "uByVector"
        } else {
            "uBitsPositioning"
        })?;
        let has_3d = match v {
            ..=122 => bits >> 3 & 1,
            123..=129 => bits >> 4 & 1,
            _ => bits >> 1 & 1,
        };
        if bits & 1 == 0 || has_3d == 0 {
            return Ok(());
        }
        let bits_3d = d.u8("uBits3d")?;
        if v <= 129 {
            d.id("uAttenuationID")?;
        }
        let automation = match v {
            ..=122 => bits_3d & 3 != 1,
            123..=126 => bits_3d >> 4 & 1 != 1,
            127..=129 => bits_3d >> 6 & 1 != 1,
            _ => bits >> 5 & 3 != 0,
        };
        if !automation {
            return Ok(());
        }
        d.u8("ePathMode")?;
        d.s32("TransitionTime")?;
        let n = d.u32("ulNumVertices")?;
        d.list("pVertices", "ulNumVertices", n, |d| {
            d.f32("Vertex.X")?;
            d.f32("Vertex.Y")?;
            d.f32("Vertex.Z")?;
            d.s32("Duration").map(drop)
        })?;
        let n = d.u32("ulNumPlayListItem")?;
        d.list("pPlayListItems", "ulNumPlayListItem", n, |d| {
            d.u32("ulVerticesOffset")?;
            d.u32("iNumVertices").map(drop)
        })?;
        d.list("Params", "ulNumPlayListItem", n, |d| {
            d.f32("fXRange")?;
            d.f32("fYRange")?;
            d.f32("fZRange").map(drop)
        })
    })
}

/// CAkParameterNodeBase__SetAuxParams
fn aux_params(d: &mut Decoder) -> Result {
    let v = d.v();
    d.node("AuxParams", |d| {
        if d.u8("byBitVector")? >> 3 & 1 == 1 {
            for _ in 0..4 {
                d.id("auxID")?;
            }
        }
        if v > 134 {
            d.id("reflectionsAuxBus")?;
        }
        Ok(())
    })
}

/// CAkParameterNode__SetAdvSettingsParams
fn adv_settings(d: &mut Decoder) -> Result {
    d.node("AdvSettingsParams", |d| {
        d.u8("byBitVector")?;
        d.u8("eVirtualQueueBehavior")?;
        d.u16("u16MaxNumInstance")?;
        d.u8("eBelowThresholdBehavior")?;
        d.u8("byBitVector").map(drop)
    })
}

/// 122 及以前为 CAkParameterNodeBase__ReadStateChunk，之后为 CAkStateAware__ReadStateChunk。
fn state_chunk(d: &mut Decoder) -> Result {
    let v = d.v();
    d.node("StateChunk", |d| {
        let groups = if v <= 122 {
            d.u32("ulNumStateGroups")?
        } else {
            let n = d.var("ulNumStateProps")?;
            d.list("stateProps", "ulNumStateProps", n, |d| {
                d.var("PropertyId")?;
                d.u8("accumType")?;
                if v > 126 {
                    d.u8("inDb")?;
                }
                Ok(())
            })?;
            d.var("ulNumStateGroups")?
        };
        d.list("pStateChunks", "ulNumStateGroups", groups, |d| {
            d.id("ulStateGroupID")?;
            if v > 154 {
                d.id("ulGroupUsageID")?;
            }
            d.u8("eStateSyncType")?;
            let n = if v <= 122 {
                d.u16("ulNumStates")?
            } else {
                d.var("ulNumStates")?
            };
            d.list("pStates", "ulNumStates", n, |d| {
                d.id("ulStateID")?;
                if v <= 145 {
                    d.id("ulStateInstanceID").map(drop)
                } else {
                    state_props(d)
                }
            })
        })
    })
}

/// AkPropBundle_float_unsigned_short___SetInitialParams
fn state_props(d: &mut Decoder) -> Result {
    d.node("AkPropBundle<float,unsigned short>", |d| {
        let n = d.u16("cProps")?;
        d.columns(
            "pProps",
            "cProps",
            n,
            &[
                (1, &|d| d.u16("pID").map(drop)),
                (1, &|d| d.f32("pValue").map(drop)),
            ],
        )
    })
}

/// SetInitialRTPC_CAkParameterNodeBase_
fn rtpc(d: &mut Decoder) -> Result {
    let v = d.v();
    let count = if v <= 141 { "ulNumRTPC" } else { "uNumCurves" };
    d.node("InitialRTPC", |d| {
        let n = d.u16(count)?;
        d.list("pRTPCMgr", count, n, |d| {
            d.id("RTPCID")?;
            d.u8("rtpcType")?;
            d.u8("rtpcAccum")?;
            if v <= 113 {
                d.u8("ParamID")?
            } else {
                d.var("ParamID")?
            };
            d.id("rtpcCurveID")?;
            d.u8("eScaling")?;
            let n = d.u16("ulSize")?;
            d.list("pRTPCMgr", "ulSize", n, |d| {
                d.f32("From")?;
                d.f32("To")?;
                d.u32("Interp").map(drop)
            })
        })
    })
}
