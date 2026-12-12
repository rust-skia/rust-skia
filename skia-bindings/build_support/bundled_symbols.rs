use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};

use super::cargo::Target;

// why: ELF and ar symbol tables point at names by offset, so each name must keep its length.
const RENAMES: &[(&[u8], &[u8])] = &[
    (b"hb_", b"hk_"),
    (b"WebP", b"SkWP"),
    (b"VP8", b"SV8"),
    (b"SharpYuv", b"SkShpYuv"),
];

const ARCHIVE_MAGIC: &[u8] = b"!<arch>\n";
const MEMBER_HEADER_SIZE: usize = 60;
const ELF_MAGIC: &[u8] = b"\x7fELF";
const SHT_SYMTAB: u32 = 2;

pub fn applies_to(target: &Target) -> bool {
    target.vendor != "apple"
        && !target.is_windows()
        && !target.is_emscripten()
        && target.architecture != "wasm32"
        && target.architecture != "wasm64"
}

pub fn rename_in_archives(archives: impl IntoIterator<Item = PathBuf>) -> io::Result<()> {
    for path in archives {
        rename_in_archive_file(&path)?;
    }
    Ok(())
}

fn rename_in_archive_file(path: &Path) -> io::Result<bool> {
    let mut archive = fs::read(path)?;
    let changed = rename_in_archive(&mut archive)
        .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
    if changed {
        fs::write(path, archive)?;
    }
    Ok(changed)
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn add(a: usize, b: usize) -> io::Result<usize> {
    a.checked_add(b)
        .ok_or_else(|| invalid("offset arithmetic overflows"))
}

fn mul(a: usize, b: usize) -> io::Result<usize> {
    a.checked_mul(b)
        .ok_or_else(|| invalid("offset arithmetic overflows"))
}

fn rename_in_names(names: &mut [u8]) -> bool {
    let mut changed = false;
    for (from, to) in RENAMES {
        debug_assert_eq!(from.len(), to.len());
        let mut at = 0;
        while at + from.len() <= names.len() {
            if names[at..].starts_with(from) {
                names[at..at + to.len()].copy_from_slice(to);
                changed = true;
                at += from.len();
            } else {
                at += 1;
            }
        }
    }
    changed
}

fn member_size(field: &[u8]) -> Option<usize> {
    let digits = std::str::from_utf8(field).ok()?.trim_matches(' ');
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

fn rename_in_archive(archive: &mut [u8]) -> io::Result<bool> {
    if !archive.starts_with(ARCHIVE_MAGIC) {
        return Err(invalid("not a System V (GNU) ar archive"));
    }
    let mut changed = false;
    let mut at = ARCHIVE_MAGIC.len();
    while at < archive.len() {
        let header = add(at, MEMBER_HEADER_SIZE)
            .ok()
            .and_then(|end| archive.get(at..end))
            .ok_or_else(|| invalid(format!("truncated member header at {at}")))?;
        let name = header[..16].to_vec();
        let size = member_size(&header[48..58])
            .ok_or_else(|| invalid(format!("invalid member size at {at}")))?;
        at += MEMBER_HEADER_SIZE;
        let member = add(at, size)
            .ok()
            .and_then(|end| archive.get_mut(at..end))
            .ok_or_else(|| invalid(format!("truncated member at {at}")))?;
        if name.starts_with(b"/ ") {
            changed |= rename_in_symbol_index(member, 4)?;
        } else if name.starts_with(b"/SYM64/") {
            changed |= rename_in_symbol_index(member, 8)?;
        } else if !name.starts_with(b"//") {
            let name = String::from_utf8_lossy(&name);
            let name = name.trim_end();
            if !member.starts_with(ELF_MAGIC) {
                return Err(invalid(format!("member {name} is not an ELF object")));
            }
            changed |= rename_in_elf(member).map_err(|e| invalid(format!("member {name}: {e}")))?;
        }
        at = add(at, size)
            .and_then(|end| add(end, size % 2))
            .map_err(|_| invalid(format!("member size at {at} overflows")))?;
    }
    Ok(changed)
}

fn rename_in_symbol_index(index: &mut [u8], word: usize) -> io::Result<bool> {
    // why: the ar symbol index stores its count big-endian on every target.
    let count = index
        .get(..word)
        .map(|bytes| bytes.iter().fold(0u64, |n, &b| n << 8 | u64::from(b)))
        .ok_or_else(|| invalid("truncated symbol index"))?;
    let names = usize::try_from(count)
        .ok()
        .and_then(|count| count.checked_add(1))
        .and_then(|words| words.checked_mul(word))
        .and_then(|start| index.get_mut(start..))
        .ok_or_else(|| invalid("truncated symbol index"))?;
    Ok(rename_in_names(names))
}

struct Elf {
    is_64: bool,
    is_le: bool,
}

struct SectionHeaderTable {
    offset: usize,
    entry_size: usize,
    count: usize,
}

impl SectionHeaderTable {
    fn entry(&self, index: usize) -> io::Result<usize> {
        add(self.offset, mul(index, self.entry_size)?)
    }
}

impl Elf {
    fn uint(&self, object: &[u8], at: usize, size: usize) -> io::Result<usize> {
        let bytes = at
            .checked_add(size)
            .and_then(|end| object.get(at..end))
            .ok_or_else(|| invalid(format!("truncated ELF object at {at}")))?;
        let fold = |n: u64, &b: &u8| n << 8 | u64::from(b);
        let value = if self.is_le {
            bytes.iter().rev().fold(0, fold)
        } else {
            bytes.iter().fold(0, fold)
        };
        usize::try_from(value).map_err(|_| invalid("ELF offset out of range"))
    }

    fn word(&self, object: &[u8], at: usize) -> io::Result<usize> {
        self.uint(object, at, if self.is_64 { 8 } else { 4 })
    }

    fn section_header_table(&self, object: &[u8]) -> io::Result<SectionHeaderTable> {
        let (offset_at, entry_size_at) = if self.is_64 {
            (0x28, 0x3a)
        } else {
            (0x20, 0x2e)
        };
        let offset = self.word(object, offset_at)?;
        let entry_size = self.uint(object, entry_size_at, 2)?;
        let mut count = self.uint(object, entry_size_at + 2, 2)?;
        // why: ELF stores a section count above 0xff00 in the first section header's size instead.
        if count == 0 && offset != 0 {
            count = self.word(object, add(offset, self.size_field())?)?;
        }
        if count != 0 {
            if offset == 0 {
                return Err(invalid("ELF sections without a section header table"));
            }
            if entry_size < self.min_entry_size() {
                return Err(invalid(format!(
                    "ELF section header size {entry_size} too small"
                )));
            }
            let end = add(offset, mul(count, entry_size)?)?;
            if end > object.len() {
                return Err(invalid("ELF section header table out of bounds"));
            }
        }
        Ok(SectionHeaderTable {
            offset,
            entry_size,
            count,
        })
    }

    fn min_entry_size(&self) -> usize {
        if self.is_64 { 64 } else { 40 }
    }

    fn offset_field(&self) -> usize {
        if self.is_64 { 0x18 } else { 0x10 }
    }

    fn size_field(&self) -> usize {
        if self.is_64 { 0x20 } else { 0x14 }
    }

    fn link_field(&self) -> usize {
        if self.is_64 { 0x28 } else { 0x18 }
    }

    fn section_range(&self, object: &[u8], header: usize) -> io::Result<Range<usize>> {
        let offset = self.word(object, add(header, self.offset_field())?)?;
        let size = self.word(object, add(header, self.size_field())?)?;
        offset
            .checked_add(size)
            .filter(|&end| end <= object.len())
            .map(|end| offset..end)
            .ok_or_else(|| invalid("ELF section out of bounds"))
    }
}

fn rename_in_elf(object: &mut [u8]) -> io::Result<bool> {
    let identification = object
        .get(4..6)
        .ok_or_else(|| invalid("truncated ELF header"))?;
    let elf = Elf {
        is_64: match identification[0] {
            1 => false,
            2 => true,
            class => return Err(invalid(format!("unknown ELF class {class}"))),
        },
        is_le: match identification[1] {
            1 => true,
            2 => false,
            data => return Err(invalid(format!("unknown ELF data encoding {data}"))),
        },
    };
    let table = elf.section_header_table(object)?;
    let mut changed = false;
    for index in 0..table.count {
        let header = table.entry(index)?;
        if elf.uint(object, add(header, 4)?, 4)? != SHT_SYMTAB as usize {
            continue;
        }
        let link = elf.uint(object, add(header, elf.link_field())?, 4)?;
        if link >= table.count {
            return Err(invalid(format!(
                "ELF symbol table links to section {link} of {}",
                table.count
            )));
        }
        let names = elf.section_range(object, table.entry(link)?)?;
        changed |= rename_in_names(&mut object[names]);
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STRTAB: &[u8] = b"\0hb_font_create\0SkWebPDecode\0VP8GetInfo\0SharpYuvConvert\0keep_me\0";
    const RENAMED_STRTAB: &[u8] =
        b"\0hk_font_create\0SkSkWPDecode\0SV8GetInfo\0SkShpYuvConvert\0keep_me\0";

    struct Layout {
        is_64: bool,
        is_le: bool,
        extended_section_count: bool,
    }

    const ELF64_LE: Layout = Layout {
        is_64: true,
        is_le: true,
        extended_section_count: false,
    };

    impl Layout {
        fn put(&self, object: &mut Vec<u8>, at: usize, size: usize, value: usize) {
            if object.len() < at + size {
                object.resize(at + size, 0);
            }
            let bytes = (value as u64).to_be_bytes();
            let bytes = &bytes[8 - size..];
            for (i, &b) in bytes.iter().enumerate() {
                let i = if self.is_le { size - 1 - i } else { i };
                object[at + i] = b;
            }
        }

        fn object(&self, strtab: &[u8]) -> Vec<u8> {
            let word = if self.is_64 { 8 } else { 4 };
            let elf = Elf {
                is_64: self.is_64,
                is_le: self.is_le,
            };
            let header_size = if self.is_64 { 64 } else { 52 };
            let entry_size = if self.is_64 { 64 } else { 40 };
            let strtab_offset = header_size;
            let table = strtab_offset + strtab.len().next_multiple_of(8);
            let mut object = vec![0; header_size];
            object[..4].copy_from_slice(ELF_MAGIC);
            object[4] = if self.is_64 { 2 } else { 1 };
            object[5] = if self.is_le { 1 } else { 2 };
            object.extend_from_slice(strtab);
            object.resize(table + 3 * entry_size, 0);

            let (offset_at, entry_size_at) = if self.is_64 {
                (0x28, 0x3a)
            } else {
                (0x20, 0x2e)
            };
            self.put(&mut object, offset_at, word, table);
            self.put(&mut object, entry_size_at, 2, entry_size);
            if self.extended_section_count {
                self.put(&mut object, table + elf.size_field(), word, 3);
            } else {
                self.put(&mut object, entry_size_at + 2, 2, 3);
            }

            let strtab_header = table + entry_size;
            self.put(&mut object, strtab_header + 4, 4, 3);
            self.put(
                &mut object,
                strtab_header + elf.offset_field(),
                word,
                strtab_offset,
            );
            self.put(
                &mut object,
                strtab_header + elf.size_field(),
                word,
                strtab.len(),
            );

            let symtab_header = table + 2 * entry_size;
            self.put(&mut object, symtab_header + 4, 4, SHT_SYMTAB as usize);
            self.put(&mut object, symtab_header + elf.link_field(), 4, 1);
            object
        }
    }

    fn member(name: &str, content: &[u8]) -> Vec<u8> {
        let mut member = format!(
            "{name:<16}{:<12}{:<6}{:<6}{:<8}{:<10}\x60\n",
            0,
            0,
            0,
            644,
            content.len()
        )
        .into_bytes();
        assert_eq!(member.len(), MEMBER_HEADER_SIZE);
        member.extend_from_slice(content);
        if content.len() % 2 == 1 {
            member.push(b'\n');
        }
        member
    }

    fn archive(members: &[Vec<u8>]) -> Vec<u8> {
        let mut archive = ARCHIVE_MAGIC.to_vec();
        for member in members {
            archive.extend_from_slice(member);
        }
        archive
    }

    fn symbol_index(word: usize, names: &[u8]) -> Vec<u8> {
        let mut index = Vec::new();
        index.extend_from_slice(&3u64.to_be_bytes()[8 - word..]);
        index.extend_from_slice(&vec![0; 3 * word]);
        index.extend_from_slice(names);
        index
    }

    fn contains(haystack: &[u8], needle: &[u8]) -> bool {
        haystack.windows(needle.len()).any(|w| w == needle)
    }

    #[test]
    fn renames_names_and_keeps_others() {
        let mut names = STRTAB.to_vec();
        rename_in_names(&mut names);
        assert_eq!(names, RENAMED_STRTAB);
    }

    #[test]
    fn renaming_twice_changes_nothing_more() {
        let mut names = STRTAB.to_vec();
        assert!(rename_in_names(&mut names));
        assert!(!rename_in_names(&mut names));
        assert_eq!(names, RENAMED_STRTAB);
    }

    #[test]
    fn renames_the_string_table_of_every_elf_layout() {
        for is_64 in [true, false] {
            for is_le in [true, false] {
                for extended_section_count in [false, true] {
                    let layout = Layout {
                        is_64,
                        is_le,
                        extended_section_count,
                    };
                    let mut object = layout.object(STRTAB);
                    rename_in_elf(&mut object).unwrap();
                    assert_eq!(
                        object,
                        layout.object(RENAMED_STRTAB),
                        "64: {is_64}, le: {is_le}"
                    );
                }
            }
        }
    }

    #[test]
    fn renames_the_symbol_index_and_objects_of_an_archive() {
        let index_names = b"hb_font_create\0SkWebPDecode\0keep_me\0";
        let object = ELF64_LE.object(STRTAB);
        let mut renamed = archive(&[
            member("/", &symbol_index(4, index_names)),
            member("font.o/", &object),
        ]);
        rename_in_archive(&mut renamed).unwrap();

        let mut expected_names = index_names.to_vec();
        rename_in_names(&mut expected_names);
        let expected = archive(&[
            member("/", &symbol_index(4, &expected_names)),
            member("font.o/", &ELF64_LE.object(RENAMED_STRTAB)),
        ]);
        assert_eq!(renamed, expected);
        assert!(contains(&renamed, b"keep_me\0"));
    }

    #[test]
    fn renames_a_64_bit_symbol_index() {
        let index_names = b"VP8GetInfo\0keep_me\0";
        let mut renamed = archive(&[member("/SYM64/", &symbol_index(8, index_names))]);
        rename_in_archive(&mut renamed).unwrap();
        assert_eq!(
            renamed,
            archive(&[member(
                "/SYM64/",
                &symbol_index(8, b"SV8GetInfo\0keep_me\0")
            )])
        );
    }

    #[test]
    fn keeps_the_long_member_names() {
        let long_names = b"hb_long_file_name_object.o/\n";
        let mut renamed = archive(&[
            member("//", long_names),
            member("/0", &ELF64_LE.object(STRTAB)),
        ]);
        rename_in_archive(&mut renamed).unwrap();
        assert!(contains(&renamed, long_names));
        assert!(contains(&renamed, RENAMED_STRTAB));
    }

    #[test]
    fn skips_odd_member_padding() {
        let odd_index = symbol_index(4, b"hb_x\0");
        assert_eq!(odd_index.len() % 2, 1);
        let mut renamed = archive(&[
            member("/", &odd_index),
            member("a.o/", &ELF64_LE.object(STRTAB)),
        ]);
        rename_in_archive(&mut renamed).unwrap();
        assert!(contains(&renamed, b"hk_x\0"));
        assert!(contains(&renamed, RENAMED_STRTAB));
    }

    #[test]
    fn rejects_input_that_is_not_an_archive() {
        let mut object = ELF64_LE.object(STRTAB);
        assert!(rename_in_archive(&mut object).is_err());
        assert!(rename_in_archive(&mut b"!<thin>\n".to_vec()).is_err());
    }

    #[test]
    fn rejects_members_that_are_not_elf_objects() {
        let mut macho = archive(&[member("a.o/", b"\xcf\xfa\xed\xfe hb_font_create")]);
        let error = rename_in_archive(&mut macho).unwrap_err();
        assert!(error.to_string().contains("not an ELF object"), "{error}");

        let mut bitcode = archive(&[member("a.o/", b"BC\xc0\xde")]);
        assert!(rename_in_archive(&mut bitcode).is_err());
    }

    #[test]
    fn rejects_unknown_elf_classes_and_truncated_objects() {
        let mut object = ELF64_LE.object(STRTAB);
        object[4] = 3;
        assert!(rename_in_elf(&mut object).is_err());

        let object = ELF64_LE.object(STRTAB);
        let mut truncated = object[..object.len() - 64].to_vec();
        assert!(rename_in_elf(&mut truncated).is_err());

        let mut truncated = archive(&[member("a.o/", &object)]);
        truncated.truncate(truncated.len() - 10);
        assert!(rename_in_archive(&mut truncated).is_err());
    }

    #[test]
    fn applies_only_to_elf_targets() {
        let target = |s: &str| crate::build_support::cargo::parse_target(s);
        assert!(applies_to(&target("x86_64-unknown-linux-gnu")));
        assert!(applies_to(&target("aarch64-unknown-linux-musl")));
        assert!(applies_to(&target("x86_64-unknown-freebsd")));
        assert!(applies_to(&target("aarch64-linux-android")));
        assert!(!applies_to(&target("aarch64-apple-darwin")));
        assert!(!applies_to(&target("x86_64-pc-windows-msvc")));
        assert!(!applies_to(&target("wasm32-unknown-emscripten")));
        assert!(!applies_to(&target("wasm32-unknown-unknown")));
        assert!(!applies_to(&target("wasm32-wasip1")));
        assert!(!applies_to(&target("wasm64-unknown-unknown")));
    }

    fn crafted_archive_member_size(size: &str) -> Vec<u8> {
        let mut archive = archive(&[member("a.o/", &ELF64_LE.object(STRTAB))]);
        let field = ARCHIVE_MAGIC.len() + 48;
        archive[field..field + 10].copy_from_slice(format!("{size:<10}").as_bytes());
        archive
    }

    #[test]
    fn rejects_member_sizes_that_overflow_or_are_not_digits() {
        for size in ["9999999999", "+100", "-1", "", "12 34"] {
            let mut archive = crafted_archive_member_size(size);
            assert!(rename_in_archive(&mut archive).is_err(), "size {size:?}");
        }
    }

    #[test]
    fn rejects_symbol_index_counts_past_the_index() {
        let mut index = symbol_index(8, b"hb_x\0");
        index[..8].copy_from_slice(&u64::MAX.to_be_bytes());
        let mut archive = archive(&[member("/SYM64/", &index)]);
        assert!(rename_in_archive(&mut archive).is_err());
    }

    fn set_section_count(object: &mut Vec<u8>, count: usize) {
        ELF64_LE.put(object, 0x3c, 2, 0);
        let table = Elf {
            is_64: true,
            is_le: true,
        }
        .word(object, 0x28)
        .unwrap();
        ELF64_LE.put(object, table + 0x20, 8, count);
    }

    #[test]
    fn rejects_section_counts_past_the_object_without_iterating() {
        for count in [4, 0xffff_ffff, usize::MAX] {
            let mut object = ELF64_LE.object(STRTAB);
            set_section_count(&mut object, count);
            assert!(rename_in_elf(&mut object).is_err(), "count {count}");
        }
    }

    #[test]
    fn rejects_sections_without_a_section_header_table() {
        let mut object = ELF64_LE.object(STRTAB);
        ELF64_LE.put(&mut object, 0x28, 8, 0);
        assert!(rename_in_elf(&mut object).is_err());
    }

    #[test]
    fn rejects_section_header_sizes_below_the_elf_layout() {
        let mut object = ELF64_LE.object(STRTAB);
        ELF64_LE.put(&mut object, 0x3a, 2, 0);
        assert!(rename_in_elf(&mut object).is_err());
    }

    #[test]
    fn rejects_symbol_tables_that_link_past_the_sections() {
        let mut object = ELF64_LE.object(STRTAB);
        let symtab_header = object.len() - 64;
        ELF64_LE.put(&mut object, symtab_header + 0x28, 4, 3);
        let error = rename_in_elf(&mut object).unwrap_err();
        assert!(error.to_string().contains("links to section 3"), "{error}");
    }

    fn scratch_file(name: &str, content: &[u8]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bundled-symbols-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn rewrites_an_archive_file_only_when_a_name_changes() {
        let original = archive(&[member("a.o/", &ELF64_LE.object(STRTAB))]);
        let renamed = archive(&[member("a.o/", &ELF64_LE.object(RENAMED_STRTAB))]);
        let untouched = archive(&[member("a.o/", &ELF64_LE.object(b"\0keep_me\0"))]);

        let path = scratch_file("original.a", &original);
        assert!(rename_in_archive_file(&path).unwrap());
        assert_eq!(fs::read(&path).unwrap(), renamed);
        assert!(!rename_in_archive_file(&path).unwrap());

        for (name, content) in [("renamed.a", &renamed), ("untouched.a", &untouched)] {
            let path = scratch_file(name, content);
            let mut permissions = fs::metadata(&path).unwrap().permissions();
            permissions.set_readonly(true);
            fs::set_permissions(&path, permissions).unwrap();
            assert!(!rename_in_archive_file(&path).unwrap(), "{name}");
            assert_eq!(&fs::read(&path).unwrap(), content);
        }
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
