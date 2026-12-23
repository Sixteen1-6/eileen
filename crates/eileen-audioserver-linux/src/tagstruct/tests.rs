use proptest::prelude::*;

use super::*;

fn written(value: &Value) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.put(value);
    writer.into_bytes()
}

fn read_one(bytes: &[u8]) -> Result<Value, TagError> {
    let mut reader = Reader::new(bytes);
    let value = reader.value()?;
    reader.end()?;
    Ok(value)
}

#[test]
fn each_value_is_written_as_pulseaudio_writes_it() {
    let mut list = Proplist::new();
    list.set_text("application.name", "Eileen");
    let cases: [(Value, &[u8]); 13] = [
        (Value::U8(7), b"B\x07"),
        (Value::U32(35), b"L\x00\x00\x00\x23"),
        (Value::U64(1 << 32), b"R\x00\x00\x00\x01\x00\x00\x00\x00"),
        (Value::S64(-1), b"r\xff\xff\xff\xff\xff\xff\xff\xff"),
        (Value::Usec(2), b"U\x00\x00\x00\x00\x00\x00\x00\x02"),
        (Value::Bool(true), b"1"),
        (Value::Bool(false), b"0"),
        (Value::String(Some("RDPSink".to_owned())), b"tRDPSink\x00"),
        (Value::String(None), b"N"),
        (Value::Arbitrary(vec![0, 1]), b"x\x00\x00\x00\x02\x00\x01"),
        (
            Value::SampleSpec(SampleSpec { format: 3, channels: 2, rate: 44_100 }),
            b"a\x03\x02\x00\x00\xac\x44",
        ),
        (Value::Cvolume(vec![0x1_0000, 0]), b"v\x02\x00\x01\x00\x00\x00\x00\x00\x00"),
        (
            Value::Proplist(list),
            b"Ptapplication.name\x00L\x00\x00\x00\x07x\x00\x00\x00\x07Eileen\x00N",
        ),
    ];
    for (value, bytes) in cases {
        assert_eq!(written(&value), bytes, "{value:?} as libpulse writes it");
        assert_eq!(read_one(bytes), Ok(value), "and read back");
    }
}

#[test]
fn a_value_cut_short_is_truncated_and_never_read_past() {
    let whole = written(&Value::Proplist({
        let mut list = Proplist::new();
        list.set_text("media.name", "a stream");
        list
    }));
    for cut in 0..whole.len() {
        let mut reader = Reader::new(&whole[..cut]);
        assert!(reader.value().is_err(), "{cut} bytes of {} do not read", whole.len());
    }
    let unended = b"tno NUL";
    assert_eq!(Reader::new(unended).value(), Err(TagError::Truncated), "a string with no NUL");
    let long = b"x\xff\xff\xff\xffab";
    assert_eq!(Reader::new(long).value(), Err(TagError::Truncated), "a length past the end");
}

#[test]
fn the_reader_refuses_what_pulseaudio_refuses() {
    let cases: [(&[u8], TagError); 9] = [
        (b"m\x21", TagError::TooManyChannels(33)),
        (b"v\xff", TagError::TooManyChannels(255)),
        (b"t\xff\x00", TagError::NotUtf8),
        (b"T\x00\x00\x00\x00\x00\x00\x00\x00", TagError::UnknownTag(b'T')),
        (b"Pt\x00L\x00\x00\x00\x00x\x00\x00\x00\x00N", TagError::BadProperty),
        (b"Pt\xc3\xa9\x00L\x00\x00\x00\x00x\x00\x00\x00\x00N", TagError::BadProperty),
        (b"Ptk\x00L\x00\x00\x00\x01x\x00\x00\x00\x00N", TagError::BadProperty),
        (b"PPN", TagError::Unexpected { expected: "a property key", found: b'P' }),
        (b"Ptk\x00B\x01", TagError::Unexpected { expected: "a u32", found: b'B' }),
    ];
    for (bytes, error) in cases {
        assert_eq!(Reader::new(bytes).value(), Err(error), "{bytes:?}");
    }
    let mut large = b"Ptk\x00L\x00\x01\x00\x01x\x00\x01\x00\x01".to_vec();
    large.extend(vec![b'a'; 0x1_0001]);
    large.push(b'N');
    assert_eq!(Reader::new(&large).value(), Err(TagError::BadProperty), "a value over 64 KiB");
    assert_eq!(Reader::new(b"L\x00\x00\x00\x01B").end(), Err(TagError::Trailing), "bytes left");
}

#[test]
fn a_text_property_is_utf8_ended_by_its_one_nul() {
    let list = Proplist(vec![
        ("a".to_owned(), b"one\0".to_vec()),
        ("b".to_owned(), b"no end".to_vec()),
        ("c".to_owned(), b"two\0nuls\0".to_vec()),
        ("d".to_owned(), b"\xff\0".to_vec()),
        ("a".to_owned(), b"again\0".to_vec()),
    ]);
    assert_eq!(list.text("a"), Some("again"), "the last entry of a key, as the server keeps it");
    for key in ["b", "c", "d", "e"] {
        assert_eq!(list.text(key), None, "{key} is not text");
    }
}

/// One of the typed readers, its value dropped.
type TypedRead = fn(&mut Reader<'_>) -> Result<(), TagError>;

#[test]
fn each_typed_reader_takes_its_own_tag_and_refuses_another() {
    let spec = SampleSpec { format: 3, channels: 2, rate: 48_000 };
    let values = [
        Value::String(Some("RDPSink".to_owned())),
        Value::String(None),
        Value::Bool(true),
        Value::Bool(false),
        Value::SampleSpec(spec),
        Value::ChannelMap(vec![1, 2]),
        Value::Cvolume(vec![0x1_0000, 0x8000]),
    ];
    let mut writer = Writer::new();
    for value in &values {
        writer.put(value);
    }
    let bytes = writer.into_bytes();
    let mut reader = Reader::new(&bytes);
    assert_eq!(reader.string(), Ok(Some("RDPSink".to_owned())), "a string");
    assert_eq!(reader.string(), Ok(None), "the null string");
    assert_eq!((reader.boolean(), reader.boolean()), (Ok(true), Ok(false)), "both booleans");
    assert_eq!(reader.sample_spec(), Ok(spec), "a sample spec");
    assert_eq!(reader.channel_map(), Ok(vec![1, 2]), "a channel map");
    assert_eq!(reader.cvolume(), Ok(vec![0x1_0000, 0x8000]), "a volume");
    assert_eq!(reader.end(), Ok(()), "each took its value's bytes and no more");
    let found = b'L';
    let a_u32 = b"L\x00\x00\x00\x01";
    let cases: [(TypedRead, &'static str); 5] = [
        (|reader| reader.string().map(drop), "a string"),
        (|reader| reader.boolean().map(drop), "a boolean"),
        (|reader| reader.sample_spec().map(drop), "a sample spec"),
        (|reader| reader.channel_map().map(drop), "a channel map"),
        (|reader| reader.cvolume().map(drop), "a volume"),
    ];
    for (read, expected) in cases {
        let refused = read(&mut Reader::new(a_u32));
        assert_eq!(refused, Err(TagError::Unexpected { expected, found }), "{expected}");
    }
}

#[test]
fn the_writer_keeps_to_what_a_server_reads() {
    let nul = written(&Value::String(Some("cut\0here".to_owned())));
    assert_eq!(nul, b"tcut\x00", "a string stops at its first NUL");
    let map = written(&Value::ChannelMap(vec![1; 40]));
    assert_eq!(map.len(), 2 + MAX_CHANNELS, "a map stops at 32 channels");
    assert_eq!(read_one(&map), Ok(Value::ChannelMap(vec![1; MAX_CHANNELS])), "and reads back");
}

fn value() -> impl Strategy<Value = Value> {
    let text = "[a-z.]{1,12}";
    let proplist =
        proptest::collection::vec((text, proptest::collection::vec(any::<u8>(), 0..16)), 0..4)
            .prop_map(Proplist);
    prop_oneof![
        any::<u8>().prop_map(Value::U8),
        any::<u32>().prop_map(Value::U32),
        any::<u64>().prop_map(Value::U64),
        any::<i64>().prop_map(Value::S64),
        any::<u64>().prop_map(Value::Usec),
        any::<bool>().prop_map(Value::Bool),
        proptest::option::of("[^\0]{0,16}").prop_map(Value::String),
        proptest::collection::vec(any::<u8>(), 0..32).prop_map(Value::Arbitrary),
        (any::<u8>(), any::<u8>(), any::<u32>()).prop_map(|(format, channels, rate)| {
            Value::SampleSpec(SampleSpec { format, channels, rate })
        }),
        proptest::collection::vec(any::<u8>(), 0..=MAX_CHANNELS).prop_map(Value::ChannelMap),
        proptest::collection::vec(any::<u32>(), 0..=MAX_CHANNELS).prop_map(Value::Cvolume),
        proplist.prop_map(Value::Proplist),
    ]
}

proptest! {
    #[test]
    fn values_read_back_as_written(values in proptest::collection::vec(value(), 0..8)) {
        let mut writer = Writer::new();
        for value in &values {
            writer.put(value);
        }
        let bytes = writer.into_bytes();
        let mut reader = Reader::new(&bytes);
        let read: Vec<Value> = values.iter().map(|_| reader.value().unwrap()).collect();
        prop_assert_eq!(read, values);
        prop_assert_eq!(reader.end(), Ok(()));
    }
}
