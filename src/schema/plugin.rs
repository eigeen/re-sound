//! Parameter blocks from wwiser wparser_plg.py (ISC, see THIRD_PARTY.md).
use super::Result;
use crate::tree::Decoder;
/// parse_plugin_params
pub(super) fn params(d: &mut Decoder, plugin: u64, name: &'static str) -> Result {
    if plugin == 0 || plugin == u32::MAX as u64 {
        return Ok(());
    }
    let size = d.u32("uSize")?;
    if size == 0 {
        return Ok(());
    }
    d.sized("AkPluginParam", "uSize", size, |d, size| {
        match plugin {
            0x00640002 => fx_src_sine_params(d)?,
            0x00650002 => fx_src_silence_params(d)?,
            0x00660002 => tone_gen_params(d, size)?,
            0x00690003 => parameter_eqfxparams(d)?,
            0x006A0003 => delay_fxparams(d, size)?,
            0x006E0003 => peak_limiter_fxparams(d)?,
            0x00730003 => fdnreverb_fxparams(d)?,
            0x00760003 => room_verb_fxparams(d)?,
            0x007D0003 => flanger_fxparams(d)?,
            0x007E0003 => guitar_distortion_fxparams(d)?,
            0x007F0003 => convolution_reverb_fxparams(d, size)?,
            0x00810003 => meter_fxparams(d, size)?,
            0x00870003 => stereo_delay_fxparams(d)?,
            0x008B0003 => gain_fxparams(d)?,
            0x008A0003 => harmonizer_fxparams(d)?,
            0x00940002 => synth_one_params(d)?,
            0x00C80002 => fx_src_audio_input_params(d)?,
            0x00041033 => i_ztrash_delay_fxparams(d)?,
            _ => return d.bytes(name, size),
        }
        if d.remaining() > 0 {
            d.bytes("padding", d.remaining())?;
        }
        Ok(())
    })
}

/// CAkFxSrcSineParams__SetParamsBlock
fn fx_src_sine_params(d: &mut Decoder) -> Result {
    d.node("AkSineFXParams", |d| {
        d.f32("fFrequency")?;
        d.f32("fGain")?;
        d.f32("fDuration")?;
        d.u32("uChannelMask")?;
        Ok(())
    })
}

/// CAkFxSrcSilenceParams__SetParamsBlock
fn fx_src_silence_params(d: &mut Decoder) -> Result {
    d.node("AkFXSrcSilenceParams", |d| {
        d.f32("fDuration")?;
        d.f32("fRandomizedLengthMinus")?;
        d.f32("fRandomizedLengthPlus")?;
        Ok(())
    })
}

/// CAkToneGenParams__SetParamsBlock
fn tone_gen_params(d: &mut Decoder, size: usize) -> Result {
    d.node("AkToneGenParams", |d| {
        d.f32("fGain")?;
        d.f32("fStartFreq")?;
        d.f32("fStopFreq")?;
        d.f32("fStartFreqRandMin")?;
        d.f32("fStartFreqRandMax")?;
        d.u8("bFreqSweep")?;
        d.u32("eGenSweep")?;
        d.f32("fStopFreqRandMin")?;
        d.f32("fStopFreqRandMax")?;
        d.u32("eGenType")?;
        d.u32("eGenMode")?;
        d.f32("fFixDur")?;
        d.f32("fAttackDur")?;
        d.f32("fDecayDur")?;
        d.f32("fSustainDur")?;
        d.f32("fSustainVal")?;
        d.f32("fReleaseDur")?;
        if size == 65 {
        } else {
            if size == 69 {
                d.u32("uChannelMask")?;
            }
        }
        Ok(())
    })
}

/// CAkParameterEQFXParams__SetParamsBlock
fn parameter_eqfxparams(d: &mut Decoder) -> Result {
    d.node("AkParameterEQFXParams", |d| {
        if d.v() <= 168 {
            let count = 3;
            d.list("Band", "", count, |d| {
                d.u32("eFilterType")?;
                d.f32("fGain")?;
                d.f32("fFrequency")?;
                d.f32("fQFactor")?;
                d.u8("bOnOff")?;
                Ok(())
            })?;
            d.f32("fOutputLevel")?;
            d.u8("bProcessLFE")?;
        } else {
            if d.v() <= 169 {
                d.f32("fOutputLevel")?;
                d.u8("bProcessLFE")?;
                let count = 8;
                d.list("Band", "", count, |d| {
                    d.u8("bOnOff")?;
                    d.u32("gap0")?;
                    d.u32("uRolloff")?;
                    d.f32("fGain")?;
                    d.f32("fFrequency")?;
                    d.f32("fQFactor")?;
                    Ok(())
                })?;
            } else {
                d.f32("fOutputGain")?;
                d.u8("bProcessLFE")?;
                d.id("uSidechainId")?;
                d.u8("bSidechainGlobalScope")?;
                let count = d.u8("uNumBands")?;
                d.u32("uBandEnabledBitfield")?;
                d.u32("uBandDynamicsEnabledBitfield")?;
                d.list("Band", "uNumBands", count, |d| {
                    d.u8("gap0")?;
                    d.u8("uBandRolloff")?;
                    d.f32("fBandFrequency")?;
                    d.f32("fBandGainDb")?;
                    d.f32("fBandQFactor")?;
                    Ok(())
                })?;
            }
        }
        Ok(())
    })
}

/// CAkDelayFXParams__SetParamsBlock
fn delay_fxparams(d: &mut Decoder, size: usize) -> Result {
    d.node("AkDelayFXParams", |d| {
        d.f32("NonRTPC.fDelayTime")?;
        d.f32("RTPC.fFeedback")?;
        d.f32("RTPC.fWetDryMix")?;
        d.f32("RTPC.fOutputLevel")?;
        d.u8("RTPC.bFeedbackEnabled")?;
        if size == 17 {
        } else {
            if size == 18 {
                d.u8("NonRTPC.bProcessLFE")?;
            }
        }
        Ok(())
    })
}

/// CAkPeakLimiterFXParams__SetParamsBlock
fn peak_limiter_fxparams(d: &mut Decoder) -> Result {
    d.node("AkPeakLimiterFXParams", |d| {
        d.f32("RTPC.fThreshold")?;
        d.f32("RTPC.fRatio")?;
        d.f32("NonRTPC.fLookAhead")?;
        d.f32("RTPC.fRelease")?;
        d.f32("RTPC.fOutputLevel")?;
        d.u8("NonRTPC.bProcessLFE")?;
        d.u8("NonRTPC.bChannelLink")?;
        Ok(())
    })
}

/// CAkFDNReverbFXParams__SetParamsBlock
fn fdnreverb_fxparams(d: &mut Decoder) -> Result {
    d.node("AkFDNReverbFXParams", |d| {
        d.f32("RTPC.fReverbTime")?;
        d.f32("RTPC.fHFRatio")?;
        let delays = d.u32("NonRTPC.uNumberOfDelays")?;
        d.f32("RTPC.fDryLevel")?;
        d.f32("RTPC.fWetLevel")?;
        d.f32("NonRTPC.fPreDelay")?;
        d.u8("NonRTPC.uProcessLFE")?;
        let delay_mode = d.u32("NonRTPC.uDelayLengthsMode")?;
        if delay_mode == 1 && delays != 0 {
            d.list("delays", "NonRTPC.uNumberOfDelays", delays, |d| {
                d.f32("RTPC.fDelayTime")?;
                Ok(())
            })?;
        }
        Ok(())
    })
}

/// CAkRoomVerbFXParams__SetParamsBlock
fn room_verb_fxparams(d: &mut Decoder) -> Result {
    d.node("AkStereoDelayFXParams", |d| {
        d.node("RTPCParams", |d| {
            d.f32("fDecayTime")?;
            d.f32("fHFDamping")?;
            d.f32("fDiffusion")?;
            d.f32("fStereoWidth")?;
            d.f32("fFilter1Gain")?;
            d.f32("fFilter1Freq")?;
            d.f32("fFilter1Q")?;
            d.f32("fFilter2Gain")?;
            d.f32("fFilter2Freq")?;
            d.f32("fFilter2Q")?;
            d.f32("fFilter3Gain")?;
            d.f32("fFilter3Freq")?;
            d.f32("fFilter3Q")?;
            d.f32("fFrontLevel")?;
            d.f32("fRearLevel")?;
            d.f32("fCenterLevel")?;
            d.f32("fLFELevel")?;
            d.f32("fDryLevel")?;
            d.f32("fERLevel")?;
            d.f32("fReverbLevel")?;
            Ok(())
        })?;
        d.node("InvariantParams", |d| {
            d.u8("bEnableEarlyReflections")?;
            d.u32("uERPattern")?;
            d.f32("fReverbDelay")?;
            d.f32("fRoomSize")?;
            d.f32("fERFrontBackDelay")?;
            d.f32("fDensity")?;
            d.f32("fRoomShape")?;
            d.u32("uNumReverbUnits")?;
            d.u8("bEnableToneControls")?;
            d.u32("eFilter1Pos")?;
            d.u32("eFilter1Curve")?;
            d.u32("eFilter2Pos")?;
            d.u32("eFilter2Curve")?;
            d.u32("eFilter3Pos")?;
            d.u32("eFilter3Curve")?;
            d.f32("fInputCenterLevel")?;
            d.f32("fInputLFELevel")?;
            Ok(())
        })?;
        d.node("AlgorithmTunings", |d| {
            d.f32("fDensityDelayMin")?;
            d.f32("fDensityDelayMax")?;
            d.f32("fDensityDelayRdmPerc")?;
            d.f32("fRoomShapeMin")?;
            d.f32("fRoomShapeMax")?;
            d.f32("fDiffusionDelayScalePerc")?;
            d.f32("fDiffusionDelayMax")?;
            d.f32("fDiffusionDelayRdmPerc")?;
            d.f32("fDCFilterCutFreq")?;
            d.f32("fReverbUnitInputDelay")?;
            d.f32("fReverbUnitInputDelayRmdPerc")?;
            Ok(())
        })?;
        Ok(())
    })
}

/// CAkFlangerFXParams__SetParamsBlock
fn flanger_fxparams(d: &mut Decoder) -> Result {
    d.node("AkFlangerFXParams", |d| {
        d.f32("NonRTPC.fDelayTime")?;
        d.f32("RTPC.fDryLevel")?;
        d.f32("RTPC.fFfwdLevel")?;
        d.f32("RTPC.fFbackLevel")?;
        d.f32("RTPC.fModDepth")?;
        d.f32("RTPC.modParams.lfoParams.fFrequency")?;
        d.u32("RTPC.modParams.lfoParams.eWaveform")?;
        d.f32("RTPC.modParams.lfoParams.fSmooth")?;
        d.f32("RTPC.modParams.lfoParams.fPWM")?;
        d.f32("RTPC.modParams.phaseParams.fPhaseOffset")?;
        d.u32("RTPC.modParams.phaseParams.ePhaseMode")?;
        d.f32("RTPC.modParams.phaseParams.fPhaseSpread")?;
        d.f32("RTPC.fOutputLevel")?;
        d.f32("RTPC.fWetDryMix")?;
        d.u8("NonRTPC.bEnableLFO")?;
        d.u8("NonRTPC.bProcessCenter")?;
        d.u8("NonRTPC.bProcessLFE")?;
        Ok(())
    })
}

/// CAkGuitarDistortionFXParams__SetParamsBlock
fn guitar_distortion_fxparams(d: &mut Decoder) -> Result {
    d.node("AkGuitarDistortionFXParams", |d| {
        let count = 3;
        d.list("PreEQ", "", count, |d| {
            d.u32("eFilterType")?;
            d.f32("fGain")?;
            d.f32("fFrequency")?;
            d.f32("fQFactor")?;
            d.u8("bOnOff")?;
            Ok(())
        })?;
        d.list("PostEQ", "", count, |d| {
            d.u32("eFilterType")?;
            d.f32("fGain")?;
            d.f32("fFrequency")?;
            d.f32("fQFactor")?;
            d.u8("bOnOff")?;
            Ok(())
        })?;
        d.node("AkDistortionParams", |d| {
            d.u32("eDistortionType")?;
            d.f32("fDrive")?;
            d.f32("fTone")?;
            d.f32("fRectification")?;
            d.f32("fOutputLevel")?;
            d.f32("fWetDryMix")?;
            Ok(())
        })?;
        Ok(())
    })
}

/// CAkConvolutionReverbFXParams__SetParamsBlock
fn convolution_reverb_fxparams(d: &mut Decoder, size: usize) -> Result {
    d.node("AkConvolutionReverbFXParams", |d| {
        d.f32("fPreDelay")?;
        d.f32("fFrontRearDelay")?;
        d.f32("fStereoWidth")?;
        d.f32("fInputCenterLevel")?;
        d.f32("fInputLFELevel")?;
        if size <= 48 {
        } else {
            if size >= 52 {
                d.f32("fInputStereoWidth")?;
            }
        }
        d.f32("fFrontLevel")?;
        d.f32("fRearLevel")?;
        d.f32("fCenterLevel")?;
        d.f32("fLFELevel")?;
        d.f32("fDryLevel")?;
        d.f32("fWetLevel")?;
        d.u32("eAlgoType")?;
        if size >= 56 {
            d.f32("unknown?")?;
        }
        if size >= 57 {
            d.u8("unknown?")?;
        }
        Ok(())
    })
}

/// CAkMeterFXParams__SetParamsBlock
fn meter_fxparams(d: &mut Decoder, size: usize) -> Result {
    d.node("AkMeterFXParams", |d| {
        if size < 32 {
            d.f32("RTPC.fAttack")?;
            d.f32("RTPC.fRelease")?;
            d.f32("RTPC.fMin")?;
            d.f32("RTPC.fMax")?;
            d.f32("RTPC.fHold")?;
            if size >= 28 {
                d.u8("RTPC.bInfiniteHold")?;
            }
            d.u8("NonRTPC.eMode")?;
            if size >= 27 {
                d.u8("NonRTPC.eScope")?;
            }
            if size >= 26 {
                d.u8("NonRTPC.bApplyDownstreamVolume")?;
            }
            d.u32("NonRTPC.uGameParamID")?;
        } else {
            d.u16("MeterParams.gap4")?;
            d.u32("MeterParams.mixdownCfg.uFullCfg")?;
            d.u8("MeterParams.bApplyDownstreamVolume")?;
            d.u8("MeterParams.bInfiniteHold")?;
            d.u32("BallisticParams.uGameParamID")?;
            d.f32("BallisticParams.fAttack")?;
            d.f32("BallisticParams.fHold")?;
            d.f32("BallisticParams.fRelease")?;
            d.f32("BallisticParams.fMin")?;
            d.f32("BallisticParams.fMax")?;
        }
        Ok(())
    })
}

/// CAkStereoDelayFXParams__SetParamsBlock
fn stereo_delay_fxparams(d: &mut Decoder) -> Result {
    d.node("AkStereoDelayFXParams", |d| {
        let count = 2;
        d.list("StereoDelayParams", "", count, |d| {
            d.u32("eInputType")?;
            d.f32("fDelayTime")?;
            d.f32("fFeedback")?;
            d.f32("fCrossFeed")?;
            Ok(())
        })?;
        d.u32("eFilterType")?;
        d.node("AkStereoDelayFilterParams", |d| {
            d.f32("fFilterGain")?;
            d.f32("fFilterFrequency")?;
            d.f32("fFilterQFactor")?;
            Ok(())
        })?;
        d.f32("fDryLevel")?;
        d.f32("fWetLevel")?;
        d.f32("fFrontRearBalance")?;
        d.u8("bEnableFeedback")?;
        d.u8("bEnableCrossFeed")?;
        Ok(())
    })
}

/// CAkGainFXParams__SetParamsBlock
fn gain_fxparams(d: &mut Decoder) -> Result {
    d.node("AkGainFXParams", |d| {
        d.f32("fFullbandGain")?;
        d.f32("fLFEGain")?;
        Ok(())
    })
}

/// CAkHarmonizerFXParams__SetParamsBlock
fn harmonizer_fxparams(d: &mut Decoder) -> Result {
    d.node("AkHarmonizerFXParams", |d| {
        let count = 2;
        d.list("Voice", "", count, |d| {
            d.u8("bEnable")?;
            d.f32("fPitchFactor")?;
            d.f32("fGain")?;
            d.node("AkVoiceFilterParams", |d| {
                d.u32("eFilterType")?;
                d.f32("fFilterGain")?;
                d.f32("fFilterFrequency")?;
                d.f32("fFilterQFactor")?;
                Ok(())
            })?;
            Ok(())
        })?;
        d.u32("eInputType")?;
        d.f32("fDryLevel")?;
        d.f32("fWetLevel")?;
        d.u32("uWindowSize")?;
        d.u8("bProcessLFE")?;
        d.u8("bSyncDry")?;
        Ok(())
    })
}

/// CAkSynthOneParams__SetParamsBlock
fn synth_one_params(d: &mut Decoder) -> Result {
    d.node("AkSynthOneParams", |d| {
        d.u8("eFreqMode")?;
        d.f32("fBaseFreq")?;
        d.u8("eOpMode")?;
        d.f32("fOutputLevel")?;
        d.u8("eNoiseType")?;
        d.f32("fNoiseLevel")?;
        d.f32("fFmAmount")?;
        d.u8("bOverSampling")?;
        d.u8("eOsc1Waveform")?;
        d.u8("bOsc1Invert")?;
        d.u32("iOsc1Transpose")?;
        d.f32("fOsc1Level")?;
        d.f32("fOsc1Pwm")?;
        d.u8("eOsc2Waveform")?;
        d.u8("bOsc2Invert")?;
        d.u32("iOsc2Transpose")?;
        d.f32("fOsc2Level")?;
        d.f32("fOsc2Pwm")?;
        Ok(())
    })
}

/// CAkFxSrcAudioInputParams__SetParamsBlock
fn fx_src_audio_input_params(d: &mut Decoder) -> Result {
    d.node("AkFXSrcAudioInputParams", |d| {
        d.f32("fGain")?;
        Ok(())
    })
}

/// iZTrashDelayFXParams__SetParamsBlock
fn i_ztrash_delay_fxparams(d: &mut Decoder) -> Result {
    d.node("iZTrashDelayFXParams", |d| {
        d.f32("fDryOut")?;
        d.f32("fWetOut")?;
        d.f32("fLowCutoff")?;
        d.f32("fLowQ")?;
        d.f32("fHighCutoff")?;
        d.f32("fHighQ")?;
        d.f32("fAmount")?;
        d.f32("fFeedback")?;
        d.f32("fTrash")?;
        d.u32("bHasChanged")?;
        Ok(())
    })
}
