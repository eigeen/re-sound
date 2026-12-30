# re-sound

Rust library and CLI for editing little-endian Wwise sound banks and AKPK packages.
Supply encoded WEMs. The library does no encoding, decoding or game archive extraction.

## Coverage

| Input | Read and write | Editing |
| --- | --- | --- |
| Bank 140 and 145 | Raw sections, DIDX/DATA, bounded HIRC objects | Embedded and prefetch media, selected existing object fields |
| Other bank versions | Raw sections and opaque object payloads when framing matches | No inferred HIRC layout or automatic alignment |
| AKPK with 20-byte WEM records | Streamed files and standalone indexes | WEM tables keyed by ID and language, including block offsets |

No-edit round trips preserve unknown sections, object bytes, padding and entry order.
Use `BnkRaw` and `Pck::write_to` for archival copies. Editing media rebuilds indexes and
padding. A package with a nonempty bank or external table can be copied, but repacking it
is rejected because those offsets cannot safely be relocated.

## CLI

Build with `cargo build --release`. File extensions are optional. Destinations must be new.
Use `--json` before `info`, `list`, `events` or `verify` for machine-readable output.

```sh
re-sound info effects.bnk
re-sound --json list music.bnk
re-sound --json events events.bnk effects.bnk music.bnk streams.pck
re-sound export effects.bnk media
re-sound pack effects.bnk packed.bnk media
re-sound replace effects.bnk edited.bnk 123 replacement.wem
re-sound add effects.bnk larger.bnk 789 new.wem
re-sound remove larger.bnk smaller.bnk 789
re-sound verify edited.bnk
```

`pack` uses a template and replaces the entire index with files named `ID.wem` (bank)
or `ID_LANG.wem` (package, default language 0). Use `replace` for a partial change.
Adding or removing media does not create an event or remove references. Retarget those
explicitly. Verification checks container structure and ranges, and does not establish
codec compatibility, reference completeness, or playback.

### Streamed music

```sh
re-sound replace streams.pck new.pck 123:0 replacement.wem
re-sound index new.pck new-index.pck
re-sound prefetch music.bnk new.bnk 123 replacement.wem 5200
re-sound edit new.bnk retargeted.bnk 456 source 123 789 5400
re-sound edit music.bnk longer.bnk 321 duration 41000
re-sound edit longer.bnk points.bnk 321 cues 111 40000
re-sound edit effects.bnk quieter.bnk 567 volume -6
re-sound edit effects.bnk repeated.bnk 678 loops 3
```

Use the complete PCK for replacement, then regenerate any companion index. For a
prefetched source, also refresh the matching bank with the same WEM and a valid
prefix length in bytes. The example lengths are illustrative. Pure streaming needs
no prefix. A standalone index requires supplying all retained payloads during packing.

`source` takes the object ID, old and new media IDs and new in-memory byte count.
It updates matching track clips as well. Duration and entry/exit cue positions are
milliseconds. Cues identify segment boundaries. They do not set playlist repetitions,
change clip trims or write loop metadata inside a WEM. Volume is in dB. Loop counts
are available for supported random/sequence containers and existing sound loop
properties. Unsupported layouts, missing fields and ambiguous object IDs return errors.

`events` follows Play actions, node parents and music children across the supplied
files. It lists candidate sound or track IDs, source IDs, storage modes and media
locations. Supply one coherent set of banks and packages per invocation. Missing
media yields an empty location list. Unrecognized nodes can leave gaps, duplicate IDs
may yield multiple candidates and runtime switch conditions are not evaluated.

## Rust API

```rust
use re_sound::bnk::{BnkRaw, Edit, WemData};
use std::{fs::File, io::BufReader};

let mut bank = BnkRaw::read_from(&mut BufReader::new(File::open("effects.bnk")?))?;
bank.validate()?;
bank.replace_wem_data(&[WemData { id: 123, data: std::fs::read("new.wem")? }])?;
bank.edit_object(456, Edit::VolumeDb(-3.0))?;
bank.write_to(&mut File::create_new("edited.bnk")?)?;
```

See also `objects`, `extract_wem_data`, `add_wem`, `remove_wem`, `set_wems`,
`replace_prefetch` and `catalog::Catalog`. The raw bank is memory-resident.
`BnkDeep::parse_from_raw` and the deprecated `Bnk` alias remain available.
Objects which fail decoding or cannot re-encode exactly use `HircEntryPayload::Unknown`.
Unrepresentable DATA gaps and malformed HIRC framing use `SectionPayload::Unk`.
Use `objects()` for version-aware source IDs and sizes. Legacy sound field names
are retained for serialized data compatibility.

```rust
use re_sound::pck::{Media, Pck, PckEdit};
use std::{fs::File, path::Path};

let mut p = Pck::from_file("streams.pck")?;
let edit = PckEdit::Replace {
    id: 123, language: 0, data: Media::File(Path::new("new.wem")),
};
p.repack(&mut File::create_new("new.pck")?, &[edit])?;
Pck::from_file("new.pck")?.write_index(&mut File::create_new("new-index.pck")?)?;
```

`Pck::repack` streams unchanged payloads and replacement files into a separate
writer. It leaves the input header intact. `PckHeader::write_to` is the lower-level
header serializer for manually constructed or modified headers. Use
`PckWemEntry::byte_offset()` to convert block units to bytes.

## Development

Run `cargo test --locked` for synthetic tests. Set `RE_SOUND_SAMPLES` to a local
file or a directory of extracted samples and run
`cargo test --locked --test local -- --nocapture`. Missing paths print SKIP.
The test compares original bytes, changes media sizes, reopens outputs and checks
unmodified package entries. It needs temporary disk space for one repacked PCK.
Keep game assets out of source control.

Version selection lives in `src/bnk/layout.rs`. Add a layout only after checking
real samples and validating object offsets. The local verification set covered
Dragon’s Dogma 2 (140), Monster Hunter Wilds beta and existing Wilds samples (145).
Bank 154 was unavailable. No in-game playback was tested. The
[wwiser](https://github.com/bnnm/wwiser) parser was consulted for format differences
and used to cross-check output. Object definitions under `src/schema` are ported from it;
see [THIRD_PARTY.md](THIRD_PARTY.md) and [docs/architecture.md](docs/architecture.md).
