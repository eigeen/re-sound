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
        plugin_params(d, plugin, "uSize", "pParam")?;
    }
    Ok(())
}

/// parse_plugin_params。样板只保留原始字节，各插件的参数定义由后续批次移植。
fn plugin_params(d: &mut Decoder, plugin: u64, size: &'static str, name: &'static str) -> Result {
    if plugin == 0 || plugin == u64::from(u32::MAX) {
        return Ok(());
    }
    match d.u32(size)? {
        0 => Ok(()),
        n => d.sized("AkPluginParam", size, n, |d, n| d.bytes(name, n)),
    }
}
