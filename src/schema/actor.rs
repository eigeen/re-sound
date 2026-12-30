use super::{Result, graph, node};
use crate::tree::Decoder;

/// CAkState__SetInitialValues
pub(super) fn state(d: &mut Decoder) -> Result {
    d.node("StateInitialValues", |d| {
        if d.v() > 126 {
            return node::state_props(d);
        }
        d.node("AkPropBundle<float>", |d| {
            let n = d.u8("cProps")?;
            d.columns(
                "pProps",
                "cProps",
                n,
                &[
                    (1, &|d| d.u8("pID").map(drop)),
                    (1, &|d| d.f32("pValue").map(drop)),
                ],
            )
        })
    })
}
/// CAkEvent__SetInitialValues
pub(super) fn event(d: &mut Decoder) -> Result {
    d.node("EventInitialValues", |d| {
        if d.v() > 154 {
            d.u8("gap20_0")?;
            d.u16("instanceLimit")?;
            d.f32("cooldownTime")?;
        }
        let name = "ulActionListSize";
        let n = if d.v() <= 122 {
            d.u32(name)?
        } else {
            d.var(name)?
        };
        d.list("actions", name, n, |d| d.id("ulActionID").map(drop))
    })
}
/// CAkActionExcept__SetExceptParams
fn exceptions(d: &mut Decoder) -> Result {
    d.node("ExceptParams", |d| {
        let name = "ulExceptionListSize";
        let n = if d.v() <= 122 {
            d.u32(name)?
        } else {
            d.var(name)?
        };
        d.list("listElementException", name, n, |d| {
            d.id("ulID")?;
            d.u8("bIsBus")?;
            Ok(())
        })
    })
}
/// CAkBankMgr__ReadAction, CAkAction__SetInitialValues and CAkAction__Create dispatch.
pub(super) fn action(d: &mut Decoder) -> Result {
    let a = d.u16("ulActionType")? >> 8;
    if !matches!(a,1..=0x17|0x19..=0x23|0x30..=0x37) {
        return d.fail("ulActionType", "unknown action");
    }
    d.node("ActionInitialValues", |d| {
        d.id("idExt")?;
        d.u8("idExt_4")?;
        node::prop_bundle(d)?;
        node::ranged_bundle(d)?;
        match a {
            1..=3 | 0x22 => d.node("ActiveActionParams", |d| {
                d.u8("byBitVector")?;
                if a != 0x22 && !(a == 1 && d.v() <= 122) {
                    d.node(
                        match a {
                            1 => "StopActionSpecificParams",
                            2 => "PauseActionSpecificParams",
                            _ => "ResumeActionSpecificParams",
                        },
                        |d| d.u8("byBitVector").map(drop),
                    )?;
                }
                exceptions(d)
            }),
            4 | 5 | 0x23 => d.node("PlayActionParams", |d| {
                d.u8("byBitVector")?;
                d.id(if d.v() <= 126 { "fileID" } else { "bankID" })?;
                if d.v() >= 144 {
                    d.u32("bankType")?;
                }
                Ok(())
            }),
            6..=15 | 0x13 | 0x14 | 0x20 | 0x30 => d.node("ValueActionParams", |d| {
                d.u8("byBitVector")?;
                if a >= 8 {
                    let game = matches!(a, 0x13 | 0x14);
                    d.node(
                        if game {
                            "GameParameterActionSpecificParams"
                        } else {
                            "AkPropActionSpecificParams"
                        },
                        |d| {
                            if game {
                                d.u8("bBypassTransition")?;
                            }
                            d.u8("eValueMeaning")?;
                            d.node(
                                if game {
                                    "RANGED_PARAMETER<float>"
                                } else {
                                    "RandomizerModifier"
                                },
                                |d| {
                                    d.f32("base")?;
                                    d.f32("min")?;
                                    d.f32("max")?;
                                    Ok(())
                                },
                            )
                        },
                    )?;
                }
                exceptions(d)
            }),
            0x12 => d.node("StateActionParams", |d| {
                d.id("ulStateGroupID")?;
                d.id("ulTargetStateID")?;
                Ok(())
            }),
            0x19 => d.node("SwitchActionParams", |d| {
                d.id("ulSwitchGroupID")?;
                d.id("ulSwitchStateID")?;
                Ok(())
            }),
            0x1a | 0x1b if d.v() >= 150 => Ok(()),
            0x1a | 0x1b | 0x33..=0x37 => d.node("BypassFXActionParams", |d| {
                d.u8("bIsBypass")?;
                d.u8(if d.v() <= 145 {
                    "uTargetMask"
                } else {
                    "byFxSlot"
                })?;
                exceptions(d)
            }),
            0x1e => d.node("SeekActionParams", |d| {
                d.u8("bIsSeekRelativeToDuration")?;
                d.node("RandomizerModifier", |d| {
                    d.f32("fSeekValue")?;
                    d.f32("fSeekValueMin")?;
                    d.f32("fSeekValueMax")?;
                    Ok(())
                })?;
                d.u8("bSnapToNearestMarker")?;
                exceptions(d)
            }),
            0x31 | 0x32 => d.node("SetFXActionParams", |d| {
                d.u8("bIsAudioDeviceElement")?;
                d.u8("uSlotIndex")?;
                d.id("uFXID")?;
                d.u8("bIsShared")?;
                exceptions(d)
            }),
            _ => Ok(()),
        }
    })
}
/// CAkParentNode_CAkParameterNode___SetChildren
pub(super) fn children(d: &mut Decoder) -> Result {
    d.node("Children", |d| {
        let n = d.u32("ulNumChilds")?;
        d.list("mapChild", "ulNumChilds", n, |d| {
            d.id("ulChildID").map(drop)
        })
    })
}
/// CAkRanSeqCntr__SetInitialValues
pub(super) fn random(d: &mut Decoder) -> Result {
    d.node("RanSeqCntrInitialValues", |d| {
        node::node_base_params(d)?;
        d.u16("sLoopCount")?;
        d.u16("sLoopModMin")?;
        d.u16("sLoopModMax")?;
        d.f32("fTransitionTime")?;
        d.f32("fTransitionTimeModMin")?;
        d.f32("fTransitionTimeModMax")?;
        d.u16("wAvoidRepeatCount")?;
        d.u8("eTransitionMode")?;
        d.u8("eRandomMode")?;
        d.u8("eMode")?;
        d.u8("byBitVector")?;
        children(d)?;
        d.node("CAkPlayList", |d| {
            let n = d.u16("ulPlayListItem")?;
            d.list("pItems", "ulPlayListItem", n, |d| {
                d.id("ulPlayID")?;
                d.s32("weight")?;
                Ok(())
            })
        })
    })
}
/// CAkSwitchCntr__SetInitialValues
pub(super) fn switch(d: &mut Decoder) -> Result {
    d.node("SwitchCntrInitialValues", |d| {
        node::node_base_params(d)?;
        d.u8("eGroupType")?;
        d.id("ulGroupID")?;
        d.id("ulDefaultSwitch")?;
        d.u8("bIsContinuousValidation")?;
        children(d)?;
        let n = d.u32("ulNumSwitchGroups")?;
        d.list("SwitchList", "ulNumSwitchGroups", n, |d| {
            d.id("ulSwitchID")?;
            let n = d.u32("ulNumItems")?;
            d.list("NodeList", "ulNumItems", n, |d| d.id("NodeID").map(drop))
        })?;
        let n = d.u32("ulNumSwitchParams")?;
        d.list("rParams", "ulNumSwitchParams", n, |d| {
            d.id("ulNodeID")?;
            d.u8("byBitVector")?;
            if d.v() <= 150 {
                d.u8("byBitVector")?;
            }
            d.s32("FadeOutTime")?;
            d.s32("FadeInTime")?;
            Ok(())
        })
    })
}
/// CAkActorMixer__SetInitialValues
pub(super) fn mixer(d: &mut Decoder) -> Result {
    d.node("ActorMixerInitialValues", |d| {
        node::node_base_params(d)?;
        children(d)
    })
}
/// CAkLayerCntr__SetInitialValues, CAkLayer__SetInitialValues
pub(super) fn layer_container(d: &mut Decoder) -> Result {
    d.node("LayerCntrInitialValues", |d| {
        node::node_base_params(d)?;
        children(d)?;
        let n = d.u32("ulNumLayers")?;
        d.list("pLayers", "ulNumLayers", n, |d| {
            d.id("ulLayerID")?;
            d.node("LayerInitialValues", |d| {
                node::rtpc(d)?;
                d.id("rtpcID")?;
                d.u8("rtpcType")?;
                let n = d.u32("ulNumAssoc")?;
                d.list("assocs", "ulNumAssoc", n, |d| {
                    d.id("ulAssociatedChildID")?;
                    let n = d.u32("ulCurveSize")?;
                    graph(d, "pRTPCMgr", "ulCurveSize", n)
                })
            })
        })?;
        if d.v() > 118 {
            d.u8("bIsContinuousValidation")?;
        }
        Ok(())
    })
}
