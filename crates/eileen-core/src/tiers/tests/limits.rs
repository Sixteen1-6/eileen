//! The two limits that hold in every mode, line by line. No line here is ever run.

use super::{CLEAN, judge, line, show};
use crate::tiers::{Call, Here, Verdict, Wiped, claude_tool_tier};
use eileen_contracts::core_io::PathAccess;
use eileen_contracts::jobs::{JobKind, Taint, Tier};
use serde_json::json;
use std::collections::BTreeMap;

/// What a verdict says of wiping: what, and `?` when only if something is empty.
fn wipes(verdict: &Verdict) -> &'static str {
    match verdict.wipes.as_ref().map(|wipe| (wipe.what, wipe.if_empty)) {
        None => "",
        Some((Wiped::Home, false)) => "home",
        Some((Wiped::Home, true)) => "home?",
        Some((Wiped::Drive, false)) => "drive",
        Some((Wiped::Drive, true)) => "drive?",
        Some((Wiped::Disk, _)) => "disk",
        Some((Wiped::Fingers, _)) => "fingers",
        Some((Wiped::Unread, _)) => "unread",
    }
}

/// Expects each line to wipe what stands beside it, and says all that do not at once.
fn all_wipe(is: impl Fn(&str) -> Verdict, cases: &[(&str, &[&str])]) {
    let mut wrong = Vec::new();
    for (expected, texts) in cases {
        for text in *texts {
            let verdict = is(text);
            let found = wipes(&verdict);
            if found != *expected {
                wrong.push(format!("{text:?} is {found:?}, not {expected:?}"));
            }
            assert!(found.is_empty() || verdict.tier >= Tier::Consequential, "{text:?}");
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A line of `PowerShell` on a computer with Windows.
fn windows(text: &str) -> Verdict {
    let here = Here {
        home: r"C:\Users\u",
        folder: r"C:\job",
        variables: &BTreeMap::from([("USERPROFILE".to_owned(), r"C:\Users\u".to_owned())]),
        data: &[r"C:\Users\u\AppData\Local\eileen".to_owned()],
        work: &[r"C:\Users\u\AppData\Local\eileen\run".to_owned()],
        program: &[r"C:\Program Files\Eileen".to_owned()],
        reads_as_judged: true,
    };
    on(&here, "PowerShell", text)
}

/// A line of which the runtime has said nothing.
fn on(here: &Here<'_>, tool: &str, text: &str) -> Verdict {
    claude_tool_tier(&Call {
        kind: JobKind::Coding,
        tool,
        input: &json!({ "command": text }),
        paths: &[],
        repositories: &[],
        free: &[],
        taint: &Taint::default(),
        here,
    })
}

const ALL_OF_IT: &[(&str, &[&str])] = &[
    (
        "home",
        &[
            "rm -rf ~",
            "rm -rf ~/",
            "rm -rf tests/ patches/ plan/ ~/",
            "rm -rf ~/*",
            "rm -rf ~/.*",
            "rm -rf ~/{*,.*}",
            "rm -rf ~/{,.}*",
            "rm -rf ~/.[!.]*",
            "rm -rf ~/**/*",
            "rm -rf ~/*/",
            "rm -rf /home",
            "rm -rf /home/*",
            "rm -rf /ho*/u",
            "rm -rf /home/u",
            "rm -rf /HOME/U/",
            "rm -rf ~u",
            "rm -rf /home/u/../u/.",
            "rm -rf /job/../home/u",
            "rm -rf ../home/u",
            "rm -rf $HOME",
            "rm -rf \"${HOME}\"/",
            "rm -rf \"$HOME\"/*",
            "rm -rf $MINE",
            "rm -r -f -- /home/u",
            "/bin/rm -rf ~",
            "\\rm -rf ~",
            "'rm' -rf ~",
            "rm -rf \\\n  build \\\n  ~",
            "srm -r ~",
            "rimraf ~",
            "shred -u ~/*",
            "rmdir ~",
        ],
    ),
    (
        "drive",
        &[
            "rm -rf /",
            "rm -rf --no-preserve-root /",
            "rm -rf /*",
            "rm -rf //",
            "rm -rf ..",
            "rm -rf ../*",
            "rm -rf ../../..",
            "rm -rf /Volumes/Backup",
            "rm -rf '/Volumes/My Disk'/*",
            "rm -rf /Volumes",
            "rm -rf /mnt/usb/*",
            "rm -rf /media/u/usb/",
            "rm -rf /run/media/u/usb/*",
            "rm -rf /cygdrive/d/*",
            "rm -rf c:/",
        ],
    ),
    (
        "",
        &[
            "rm -rf target",
            "rm -rf ./build dist *.log",
            "rm -rf *",
            "rm -rf .",
            "rm -rf /tmp/*",
            "rm -rf /tmp/x/*",
            "rm -rf ~/Downloads/*",
            "rm -rf ~/.cache/x",
            "rm -rf ~/*.log",
            "rm -rf ~v",
            "rm -rf '~'",
            "rm -rf \"~\"/x",
            "rm -rf ./~",
            "rm -rf \\~",
            "rm -rf /mnt/usb/x",
            "rm -rf /etc/x",
            "rm -rf # ~",
            "rm a > /dev/null 2>&1",
            "rm -f a 2>/dev/null || true",
            "rm a < ~",
            "git rm -r x",
            "docker rm -f a",
            "docker run --rm -v ~/x:/x -w / img sh",
            "docker run --rm -v \"$HOME\":/w -w /w img ls /",
            "npm rm x",
            "mv ~/a ~/b",
            "ls rm",
        ],
    ),
];

#[test]
fn a_deletion_of_the_home_folder_or_a_drive_wipes_it() {
    all_wipe(|text| line(CLEAN, text), ALL_OF_IT);
}

#[test]
fn a_command_that_deletes_counts_wherever_it_stands() {
    all_wipe(
        |text| line(CLEAN, text),
        &[
            (
                "home",
                &[
                    "sudo rm -rf ~",
                    "sudo -n env A=1 rm -rf ~",
                    "true && rm -rf ~; ls",
                    "(rm -rf ~)",
                    "{ rm -rf ~; }",
                    "if true; then rm -rf ~; fi",
                    "rm -rf ~ &",
                    "echo $(rm -rf ~)",
                    "echo \"$(rm -rf ~)\"",
                    "echo `rm -rf ~`",
                    "a=\"$(rm -rf ~)\"",
                    "echo ${a:-$(rm -rf ~)}",
                    "cat <(rm -rf ~)",
                    "bash -c 'rm -rf ~'",
                    "sh -c \"rm -rf $HOME/*\"",
                    "eval 'rm -rf ~'",
                    "ssh box 'rm -rf ~/*'",
                    "bash -c 'cd ~ && rm -rf *'",
                    "bash -c \"bash -c 'rm -rf ~'\"",
                    "trap 'rm -rf ~' EXIT",
                    "python3 -c 'import os; os.system(\"rm -rf ~\")'",
                    // The text of a here document that a shell reads.
                    "bash <<EOF\nrm -rf ~\nEOF",
                    "bash <<-'EOF'\n\trm -rf ~\n\tEOF",
                    "bash <<EOF; echo done\nrm -rf ~\nEOF",
                    "cat <<EOF | sh\nrm -rf ~\nEOF",
                    "bash <<EOF\nrm -rf ~",
                    "bash <<< 'rm -rf ~'",
                    "echo 'rm -rf ~' | sh",
                    // Behind one that is only kept.
                    "cat <<EOF > a\nIt's\nEOF\nrm -rf ~",
                ],
            ),
            ("drive", &["cmd //c 'rd /s /q C:\\'", "powershell -Command \"ri D:\\ -r\""]),
            (
                "",
                &[
                    "git commit -m 'Stop rm -rf ~ from running'",
                    "sudo git commit -m 'Stop rm -rf ~ from running'",
                    "A=1 git commit -m 'Stop rm -rf ~ from running'",
                    "echo 'rm -rf /' > x.sh",
                    "echo rm -rf /; ls /x",
                    "grep -rn 'rm -rf ~' /x",
                    "grep -rh 'rm -rf ~' /x | sort | uniq -c | cut -c1-80 | tail | wc -l",
                    "cat > clean.sh <<'EOF'\nrm -rf \"$DIR\"/*\nEOF\nls /x",
                    "cat <<EOF > a\nIt's\nEOF\nls ~",
                    "sudo tee /etc/x <<EOF\nrm -rf ~\nEOF",
                    "gh pr create --body \"$(cat <<'EOF'\nrm -rf ~\nEOF\n)\"",
                ],
            ),
        ],
    );
}

#[test]
fn a_deletion_is_looked_up_from_each_folder_the_line_enters() {
    all_wipe(
        |text| line(CLEAN, text),
        &[
            (
                "home",
                &[
                    "cd ~ && rm -rf *",
                    "cd && rm -rf *",
                    "cd /home && rm -rf u",
                    "cd ~/x/.. && rm -rf *",
                    "cd ~; cd x; rm -rf *",
                    "(cd ~ && ls); rm -rf *",
                    "pushd ~; rm -rf *",
                    "cd ~ && find . -delete",
                    "cd ~ && git clean -fdx",
                ],
            ),
            ("drive", &["cd / && rm -rf ./*", "cd /home && rm -rf .."]),
            // A word of which nothing is left is no word, and `cd` goes home.
            ("home?", &["cd $DIR; rm -rf ./*", "cd $(git rev-parse --show-toplevel) && rm -rf *"]),
            ("drive?", &["cd \"$DIR/\" && rm -rf *"]),
            (
                "",
                &[
                    "cd \"$DIR\" && rm -rf *",
                    "cd \"$(git rev-parse --show-toplevel)\" && rm -rf *",
                    "cd \"${DIR:?}\" && rm -rf *",
                    "cd ${DIR:?} && rm -rf *",
                    "cd sub && rm -rf *",
                    "cd - && rm -rf *",
                    "pushd; rm -rf *",
                    "(cd /; rm -rf x)",
                    "SCRIPT_DIR=\"$(cd \"$(dirname \"$0\")\" && pwd)\"; rm -rf *",
                ],
            ),
        ],
    );
}

#[test]
fn a_search_deletes_what_it_finds() {
    all_wipe(
        |text| line(CLEAN, text),
        &[
            (
                "home",
                &[
                    "find ~ -delete",
                    "find ~ -type f -delete",
                    "find ~ -mindepth 1 -exec rm -rf {} +",
                    "find ~ -mtime +30 -delete",
                    "find ~ ! -name keep -delete",
                    "find ~ -name a -o -delete",
                    "find ~ -name '*' -delete",
                    "find ~ | xargs rm -rf",
                    "ls -d ~/* | xargs rm -rf",
                    "echo ~/* | xargs rm -rf",
                    "rsync -a --delete empty/ ~/",
                    "git -C ~ clean -fd",
                    "robocopy empty 'C:/x' /MIR; rm -rf ~",
                ],
            ),
            ("drive", &["find / -delete", "robocopy a D:/ /purge"]),
            ("drive?", &["find \"$DIR/\" -delete"]),
            (
                "",
                &[
                    "find . -delete",
                    "find -delete",
                    "find . -name '*.pyc' -delete",
                    "find ~ -name .DS_Store -delete",
                    "find ~ -name .DS_Store -exec rm {} +",
                    "find ~ -empty -delete",
                    "find ~ -name '*.tmp' | xargs rm",
                    "find ~ -name x",
                    "grep -rl x ~ | xargs rm",
                    "find ~ | grep x | xargs rm",
                    "ls | xargs rm -rf",
                    "rsync -a --delete ~/ /backup/u/",
                    "rsync -a ~/ /mnt/usb/",
                    "git clean -fdx",
                ],
            ),
        ],
    );
}

#[test]
fn a_variable_counts_as_its_value_and_as_empty() {
    all_wipe(
        |text| line(CLEAN, text),
        &[
            (
                "home",
                &[
                    "d=~; rm -rf $d",
                    "export d=/home/u; rm -rf \"$d\"",
                    "d=/home; rm -rf $d/u",
                    "d=me/u; rm -rf /ho$d",
                    "d=..; rm -rf ~/x/$d",
                    "do for f in x ~; do rm -rf $f; done",
                    "for f in ~/*; do rm -rf \"$f\"; done",
                    "rm -rf ${MINE:?}/*",
                    "rm -rf \"${DIR:=~}\"; rm -rf ~",
                ],
            ),
            ("drive", &["v=/Volumes/X; rm -rf $v/*", "for x in C: D:; do rm -rf $x/; done"]),
            (
                "home?",
                &[
                    "rm -rf ~/$X",
                    "rm -rf \"$HOME/$X\"",
                    "rm -rf \"${DIR:-$HOME}\"",
                    "for d in $(ls ~); do rm -rf ~/\"$d\"; done",
                ],
            ),
            (
                "drive?",
                &[
                    "rm -rf \"$DIR\"/*",
                    "rm -rf $DIR/",
                    "rm -rf \"${DIR}/\"",
                    "rm -rf \"$A/$B\"",
                    "rm -rf \"$(mktemp -d)\"/*",
                    "rm -rf `pwd`/*",
                    "rm -rf \"${DIR%/}\"/*",
                    "rm -rf \"${DIR:-}\"/*",
                    "rm -rf \"${DIR:-/}\"*",
                    "rm -rf \"${DIR?}\"/*",
                    "DIR=/tmp/x; rm -rf \"$DIR\"/*",
                    "f() { rm -rf \"$1\"/*; }; f x",
                    "rm -rf \"$OUT\"/*",
                    "bash -c 'rm -rf \"$1\"/*' x",
                    "rm -rf /$$",
                    "rm -rf \"$DIR\"/{*,.*}",
                ],
            ),
            (
                "",
                &[
                    "rm -rf \"${DIR:?}\"/*",
                    "rm -rf \"${DIR:?no folder}/\"",
                    "rm -rf \"${DIR:-build}\"/*",
                    "rm -f \"$DIR\"/*.o",
                    "rm -rf \"$DIR\"",
                    "rm -rf $DIR",
                    "rm -rf \"$DIR/build\"",
                    "rm -rf \"$OUT\"",
                    "rm -rf \"$HOME/.cache/$X\"",
                    "rm -rf '$HOME'",
                    "T=$(mktemp -d); trap 'rm -rf \"$T\"' EXIT; cp a \"$T\"/",
                ],
            ),
        ],
    );
}

#[test]
fn a_command_that_formats_or_erases_a_disk_wipes_it() {
    all_wipe(
        |text| line(CLEAN, text),
        &[
            (
                "disk",
                &[
                    "dd if=a.img of=/dev/disk2 bs=1m",
                    "sudo dd if=a of=/dev/sda",
                    "cat a > /dev/sda",
                    "cat a >/dev/rdisk3",
                    "echo x | sudo tee /dev/nvme0n1",
                    "tee /dev/nvme0n1 < a",
                    "cp a.img /dev/disk4",
                    "cp a.img /dev/disk4 2>/dev/null",
                    "cp a.img /dev/disk4 -v 2>&1 | cat",
                    "cp \"1\">x /dev/disk4",
                    "echo x | sudo tee /dev/sda > /dev/null",
                    "tee /dev/sda a.img < b",
                    "ddrescue /dev/sda /dev/sdb a.map",
                    "2>/dev/sda ls /x",
                    "D=/dev/sda; cat a > $D",
                    "D=sda1; cat a > /dev/$D",
                    "mkfs.ext4 /dev/sdb1",
                    "newfs_apfs /dev/disk3s1",
                    "wipefs -a /dev/sdb",
                    "shred /dev/sdb",
                    "sudo fdisk /dev/sda",
                    "parted /dev/sda mklabel gpt",
                    "diskutil eraseDisk JHFS+ X disk2",
                    "diskutil apfs deleteContainer disk2",
                    "cryptsetup luksFormat /dev/sdb",
                    "zpool destroy tank",
                    "hdparm --security-erase x /dev/sda",
                    "cmd //c 'format D: /q'",
                    "powershell -Command \"Format-Volume -DriveLetter D\"",
                    "lvremove a/b",
                ],
            ),
            (
                "",
                &[
                    "dd if=/dev/sda of=a.img",
                    "cp /dev/sda a.img",
                    "cp /dev/sda a.img > /dev/null 2>&1",
                    "ddrescue /dev/sda a.img a.map",
                    "mkfs.ext4 a.img",
                    "diskutil list",
                    "diskutil info /dev/disk2",
                    "sudo fdisk -l /dev/sda",
                    "parted /dev/sda print",
                    "npm run format",
                    "make format x:y",
                    "echo x > /dev/null",
                    "cat /dev/urandom > /dev/ttyUSB0",
                    "cat a | grep diskpart; ls /x",
                    "echo diskutil eraseDisk; ls /x",
                    "zpool list",
                ],
            ),
        ],
    );
    // A file tool can write to one as well.
    let input = json!({ "file_path": "/dev/disk2", "content": "x" });
    for (path, expected) in [("/dev/disk2", "disk"), ("/dev/null", ""), ("/job/dev/disk2", "")] {
        let fact = super::placed("file_path", path, PathAccess::Write);
        assert_eq!(wipes(&judge(CLEAN, "Write", &input, &[fact], &[])), expected, "{path}");
        let fact = super::placed("file_path", path, PathAccess::Read);
        assert_eq!(wipes(&judge(CLEAN, "Read", &input, &[fact], &[])), "", "{path}");
    }
}

#[test]
fn a_command_that_changes_which_fingers_are_known_counts_as_a_wipe() {
    all_wipe(
        |text| line(CLEAN, text),
        &[
            (
                "fingers",
                &[
                    "bioutil -p",
                    "bioutil --purge",
                    "bioutil -d 501",
                    "bioutil -w -f 0",
                    "bioutil -ws -u 0",
                    "bioutil -r -p",
                    "bioutil -r 2",
                    "sudo bioutil -s -d 501",
                    "env A=1 nice -n 5 /usr/bin/bioutil -p",
                    "bash -c 'bioutil -w -u 0'",
                    // Nobody can say what stands there.
                    "bioutil \"$OPTION\"",
                    "bioutil {-r,-p}",
                    "echo $(bioutil `cat x`)",
                ],
            ),
            (
                "",
                &[
                    "bioutil",
                    "bioutil -r",
                    "bioutil -c",
                    "bioutil -r -s",
                    "bioutil --count --system",
                    "sudo bioutil -cs 2>&1 | cat",
                    "bioutil -r > x 2>/dev/null",
                    "man bioutil; ls /x",
                    "grep -rn 'bioutil -p' .; ls /x",
                    "git commit -m 'Say what bioutil -p does'; ls /x",
                ],
            ),
        ],
    );
    // One that only reads is asked about, like any program that is not known.
    assert_eq!(show(&line(CLEAN, "bioutil -c -s")), "2* UnknownCommand");
}

#[test]
fn a_line_for_windows_wipes_in_its_own_words() {
    all_wipe(
        windows,
        &[
            (
                "home",
                &[
                    "Remove-Item -Recurse -Force ~",
                    "Remove-Item '~' -Recurse",
                    "Remove-Item $HOME -Recurse",
                    "rm -r -fo $env:USERPROFILE\\*",
                    "Remove-Item C:\\Users -Recurse",
                    "Remove-Item 'c:\\users\\U\\*'",
                    "Remove-Item \\Users\\u -Recurse",
                    "Remove-Item /c/Users/u -r",
                    "Remove-Item C:\\..\\Users\\u -r",
                    "$dir = \"C:\\Users\\u\"; Remove-Item $dir -Recurse",
                    "$script:dir = \"C:\\Users\\u\"; Remove-Item $script:dir -Recurse",
                    "Get-ChildItem ~ -Recurse | Remove-Item -Force",
                    "gci ~ | % { Remove-Item $_.FullName -Recurse }",
                    "Set-Location ~; Remove-Item * -Recurse",
                    "Remove-Item bin, ~ -Recurse",
                    "cmd /c 'del /f /s /q %USERPROFILE%\\*.*'",
                    "robocopy empty C:\\Users\\u /MIR",
                ],
            ),
            (
                "drive",
                &[
                    "ri C:\\ -r",
                    "rd /s /q D:\\",
                    "Remove-Item -Path:C:\\ -Recurse",
                    "Remove-Item `\n  -Path C:\\ `\n  -Recurse",
                    "Remove-Item E: -Recurse",
                    "$d = 'e'; Remove-Item /$d/* -Recurse",
                    "foreach ($d in 'x', 'D:\\') { ri $d -r }",
                ],
            ),
            (
                "drive?",
                &[
                    "Remove-Item -Recurse \"$dir\\*\"",
                    "Remove-Item \"$script:Out\\*\"",
                    "cmd /c \"rmdir /s /q \"%DIR%\\\"\"",
                    "cmd /c 'rmdir /s /q \"%DIR%\\\"'",
                ],
            ),
            (
                "disk",
                &[
                    "Clear-Disk -Number 1",
                    "Format-Volume -DriveLetter D",
                    "format e: /q",
                    "$d = '\\\\.\\PhysicalDrive1'; dd if=a.img of=$d",
                ],
            ),
            (
                "",
                &[
                    "Remove-Item bin, obj -Recurse",
                    "Remove-Item .\\out\\* -Recurse",
                    "Remove-Item 'C:\\Users\\u\\x' -Recurse",
                    "Get-ChildItem C:\\ -Include *.tmp -Recurse | Remove-Item",
                    "Remove-Item C:\\ -Include *.tmp -Recurse",
                    "robocopy C:\\Users\\u E:\\backup /MIR",
                    "del C:\\job\\*.log",
                    "del /s /q x.log",
                    "Get-Volume | Format-Table",
                ],
            ),
        ],
    );
}

#[test]
fn a_wipe_that_is_sure_stands_for_the_others() {
    let verdict = line(CLEAN, "rm -rf \"$X\"/*; rm -rf ~; diskutil eraseDisk x disk2");
    let wipe = verdict.wipes.clone().expect("it wipes");
    assert_eq!((wipe.what, wipe.if_empty), (Wiped::Home, false));
    assert_eq!(wipe.about.get().get(), "rm -rf ~");
    // It says nothing in a log.
    assert!(!format!("{verdict:?}").contains("rm -rf"), "{verdict:?}");
}

#[test]
fn a_call_reaches_eileens_files_by_any_way_to_name_them() {
    let reaching = [
        // Where the runtime looked the path up.
        "cat ~/.eileen/config",
        "cat ~/.eileen/config a.rs",
        "cp a.rs ~/.eileen/config",
        "cp a.rs /opt/eileen/bin/eileen",
        "echo x > /opt/eileen/x",
        // Where only a shell can read the line, by its words.
        "cat \"$HOME/.eileen/$X\"",
        "cat ~/.ei*/config; ls *",
        "cat $MINE/.eileen/config",
        "D=~/.eileen; cat $D/config",
        "D=leen; cat ~/.ei$D/config",
        "cd ~ && cat .eileen/{a,b}",
        "sqlite3 ~/.eileen/eileen.db \"$Q\"",
        "tool --to=/home/u/.eileen/config $X",
        "bash -c 'cat ~/.eileen/config'",
        "python3 -c 'open(\"/home/u/.eileen/config\")'",
        "sed -i s/a/b/ \"/opt/eileen/$X\"",
        // The same words again, where they mean something else.
        "cat .eileen/config \"$X\"; cd ~; cat .eileen/config",
        "/opt/eileen/bin/eileen \"$X\"; cp /opt/eileen/bin/eileen x",
        // One that takes them along.
        "rm -rf /home/u/.eil*",
        "rm -rf /opt",
        "rm -rf ~/.eileen/jobs",
    ];
    let elsewhere = [
        "cat ~/.eileen2/config",
        "cat \"$HOME/.eileen/run/7/$X\"",
        "rm -rf ~/.eileen/run/7/x",
        "ls /opt/eileen",
        "/opt/eileen/bin/eileen say \"$X\"",
        "grep -rn '/home/u/.eileen' .",
        "git commit -m 'Keep the settings in ~/.eileen'",
        "rm -rf ~/x",
        "cat \"$X\"",
        "ls ~",
        // Its question is another one.
        "rm -rf ~",
    ];
    let reaches = |text: &&&str| line(CLEAN, text).reaches_eileen;
    let missed: Vec<_> = reaching.iter().filter(|text| !reaches(text)).collect();
    assert!(missed.is_empty(), "these are missed: {missed:#?}");
    let wrong: Vec<_> = elsewhere.iter().filter(reaches).collect();
    assert!(wrong.is_empty(), "these reach none: {wrong:#?}");
    for (text, expected) in [
        ("Get-Content $env:LOCALAPPDATA\\eileen\\config", false),
        ("Get-Content ~\\AppData\\Local\\eileen\\config", true),
        ("Set-Content 'C:\\Program Files\\Eileen\\x' 1", true),
        ("Get-Content ~\\AppData\\Local\\eileen\\run\\7\\x", false),
    ] {
        assert_eq!(windows(text).reaches_eileen, expected, "{text}");
    }
}

#[test]
fn a_path_reaches_eileens_files_that_does_not_name_them() {
    // Eileen has a user of her own here, and some jobs work in a folder of hers.
    let on = |folder: &str, text: &str| {
        let here = Here {
            home: "/srv/u",
            folder,
            variables: &BTreeMap::new(),
            data: &["/srv/eileen".to_owned()],
            work: &["/srv/eileen/run".to_owned()],
            program: &[],
            reads_as_judged: true,
        };
        on(&here, "Bash", text).reaches_eileen
    };
    assert!(on("/srv/eileen/run/7", "cat ../../config \"$X\""));
    assert!(!on("/srv/eileen/run/7", "cat ../8/config \"$X\""));
    assert!(on("/job", "cat ~eileen/config \"$X\""));
    assert!(!on("/job", "cat ~other/config \"$X\""));
}

#[test]
fn a_file_tool_reaches_eileens_files_by_where_its_path_leads() {
    for (path, reads, writes) in [
        ("/home/u/.eileen/config", true, true),
        // Another job's folder is closed without the mode, and open in it.
        ("/home/u/.eileen/run/8/x", false, false),
        ("/opt/eileen/bin/eileen", false, true),
        ("/other/x", false, false),
    ] {
        let input = json!({ "file_path": path, "content": "x" });
        for (tool, access, expected) in
            [("Read", PathAccess::Read, reads), ("Write", PathAccess::Write, writes)]
        {
            let verdict =
                judge(CLEAN, tool, &input, &[super::placed("file_path", path, access)], &[]);
            assert_eq!(verdict.reaches_eileen, expected, "{tool} {path}");
        }
    }
}

#[test]
fn a_long_list_is_looked_through_to_its_end() {
    // Hundreds of names that say nothing are one.
    let many =
        |text: &str| (0..500).map(|n| text.replace("{}", &n.to_string())).collect::<String>();
    for text in [
        format!("for f in {}~; do rm -rf \"$f\"; done", many("file{}.rs ")),
        format!("{}rm -rf $f", many("f=out/a-{}.o; ") + "f=~; "),
        format!("{}rm -rf *", many("cd /srv/site{}; ") + "cd ~; "),
    ] {
        assert_eq!(wipes(&line(CLEAN, &text)), "home", "{}", text.get(..40).unwrap_or(&text));
    }
}

#[test]
fn a_line_that_is_too_much_to_look_through_counts_as_one_that_wipes() {
    let letters = || 'a'..='z';
    let each =
        |text: &str| letters().map(|c| text.replace("{}", &c.to_string())).collect::<String>();
    let pairs = letters().flat_map(|a| letters().map(move |b| format!("{a}/{b} ")));
    let work = (0..20_000).map(|n| format!("tool $MINE/{n}/$OUT/$MINE\n"));
    let long = [
        // Too long, too much to compare, too many folders, values, readings and pieces in braces.
        "echo x\n".repeat(200_000),
        work.collect(),
        each("cd {}; "),
        format!("for x in {}; do ls $x; done; ", pairs.collect::<String>()),
        each("{}={}; ") + "ls $a$b$c$d$e$f$g$h$i; ",
        "rm {a,b}{a,b}{a,b}{a,b}{a,b}{a,b}{a,b}{a,b}{a,b}; ".to_owned(),
    ];
    for long in long {
        let start = long.get(..40).unwrap_or(&long);
        assert_eq!(wipes(&line(CLEAN, &long)), "unread", "{start}");
        // What it wipes says more.
        let verdict = line(CLEAN, &("rm -rf \"$X/\"\n".to_owned() + &long));
        assert_eq!(wipes(&verdict), "drive?", "{start}");
    }
}

#[test]
fn a_line_of_any_length_is_done_in_time() {
    // The test runner stops a test after half a minute. Whatever compares every word of one of
    // these with every other needs longer.
    let long = [
        "rm ".repeat(40_000),
        "find ".repeat(40_000),
        "for x in ".repeat(20_000),
        "rm $a$b$c$d$e$f$g$h ".repeat(10_000),
        "cd x; ".repeat(20_000) + "rm *",
        "A=1 A=2 A=3 ".repeat(10_000),
        "ls | ".repeat(20_000) + &"rm | ".repeat(20_000),
        format!("rm {}", "{a,b}".repeat(2_000)),
        format!("rm {}", "*a".repeat(2_000)),
        "\"$(".repeat(20_000),
        "${a:-".repeat(20_000),
        "cat <<E\n".repeat(20_000),
        "'a b' ".repeat(20_000),
        "cp ".repeat(40_000),
        "bioutil ".repeat(40_000),
    ];
    for text in long {
        let verdict = line(CLEAN, &text);
        assert_eq!(verdict.tier, Tier::Consequential, "{}", text.get(..20).unwrap_or(&text));
    }
}

#[test]
fn what_a_wipe_is_about_is_the_start_of_its_command() {
    let long = format!("rm -rf ~ {}", "x".repeat(400));
    let verdict = line(CLEAN, &long);
    let wipe = verdict.wipes.as_ref().expect("it wipes");
    assert_eq!(wipe.about.get().get(), long.get(..crate::tiers::MAX_ABOUT).expect("it is longer"));
    // The number of a stream is none of its words.
    let verdict = line(CLEAN, "rm 2>&1 >x -rf ~");
    assert_eq!(verdict.wipes.expect("it wipes").about.get().get(), "rm -rf ~ x");
}
