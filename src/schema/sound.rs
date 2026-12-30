use super::{Result, node};
use crate::tree::Decoder;

/// CAkSound__SetInitialValues
pub(super) fn sound_initial_values(d: &mut Decoder) -> Result {
    d.node("SoundInitialValues", |d| {
        d.node("AkBankSourceData", load_source)?;
        node::node_base_params(d)
    })
}

/// CAkBankMgr__LoadSource
pub(super) fn load_source(d: &mut Decoder) -> Result {
    let v = d.v();
    let plugin = d.u32("ulPluginID")?;
    let stream = d.u8("StreamType")?;
    d.node("AkMediaInformation", |d| {
        d.id("sourceID")?;
        if v <= 112 {
            d.id("uFileID")?;
            if stream != 2 {
                d.u32("uFileOffset")?;
            }
        } else if v > 150 {
            d.u32("cacheID")?;
        }
        d.u32("uInMemoryMediaSize")?;
        d.u8("uSourceBits")?;
        Ok(())
    })?;
    let kind = plugin & 0x0F;
    if kind == 2 || v <= 126 && kind == 5 {
        super::plugin::params(d, plugin, "pParam")?;
    }
    Ok(())
}
