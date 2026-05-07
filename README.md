# re-sound

Rust utilities for reading and writing Wwise sound bank/container files.

## BNK API

Use `BnkRaw` when you only need the file header, WEM index, or embedded WEM data.
This path does not parse HIRC, so HIRC parsing errors will not block shallow audio work.

```rust
use std::{fs::File, io::BufReader};

use re_sound::bnk::{BnkRaw, WemData};

let file = File::open("sound.sbnk.1.X64")?;
let mut reader = BufReader::new(file);
let mut bank = BnkRaw::read_from(&mut reader)?;

let header = bank.parse_bkhd()?;
let wem_entries = bank.parse_didx()?;
let wem_data = bank.extract_wem_data()?;

bank.replace_wem_data(&[WemData {
    id: wem_data[0].id,
    data: std::fs::read("replacement.wem")?,
}])?;
```

Write the shallow bank back without touching unrelated sections:

```rust
use std::{fs::File, io::BufWriter};

let file = File::create("sound.modified.sbnk.1.X64")?;
let mut writer = BufWriter::new(file);
bank.write_to(&mut writer)?;
```

Use `BnkDeep` when you need full section parsing, including HIRC:

```rust
use re_sound::bnk::{BnkDeep, BnkRaw};

let raw = BnkRaw::read_from(&mut reader)?;
let deep = BnkDeep::parse_from_raw(&raw)?;
let hirc_entries = raw.parse_hirc()?;
```

`Bnk` is kept as a deprecated alias for `BnkDeep`. Prefer the explicit `BnkRaw` or `BnkDeep` names in new code.

## PCK API

Use `Pck` to read PCK headers and stream embedded WEM data:

```rust
use std::io::Read;

use re_sound::pck::Pck;

let mut pck = Pck::from_file("sound.spck.1.X64")?;
let entry_count = pck.header().wem_entries.len();

let mut data = Vec::new();
pck.wem_reader(0).unwrap().read_to_end(&mut data)?;
```
