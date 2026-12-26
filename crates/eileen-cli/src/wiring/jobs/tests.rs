//! Which runs get the jobs folder in the home, over given variables; none is made here.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use eileen_runtime::cli::RunArgs;

use super::{HOME, folder, plain};

const HOME_DIR: &str = if cfg!(windows) { r"C:\Users\ada" } else { "/home/ada" };

/// The jobs folder of a run with `args`, where only `vars` are set.
fn of(args: &RunArgs, vars: &[(&str, &str)]) -> Option<PathBuf> {
    let get = |name: &str| vars.iter().find(|(set, _)| *set == name);
    folder(args, |name| get(name).map(|(_, value)| OsString::from(value)))
}

#[test]
fn a_run_in_the_usual_data_folder_has_the_jobs_folder_in_the_home() {
    let expected = Some(Path::new(HOME_DIR).join(".eileen").join("jobs"));
    let usual = RunArgs::default();
    assert_eq!(of(&usual, &[(HOME, HOME_DIR)]), expected);
    let vars = [(HOME, HOME_DIR), ("EILEEN_DATA_DIR", ""), ("XDG_DATA_HOME", "/data")];
    assert_eq!(of(&usual, &vars), expected, "an empty EILEEN_DATA_DIR moves nothing");
}

#[test]
fn a_run_with_a_data_folder_of_its_own_has_no_jobs_folder() {
    let moved = RunArgs { data_dir: Some(PathBuf::from("data")), ..RunArgs::default() };
    assert_eq!(of(&moved, &[(HOME, HOME_DIR)]), None, "--data-dir");
    let vars = [(HOME, HOME_DIR), ("EILEEN_DATA_DIR", "data")];
    assert_eq!(of(&RunArgs::default(), &vars), None, "EILEEN_DATA_DIR");
}

#[test]
fn a_home_that_is_missing_or_no_full_path_gives_no_jobs_folder() {
    for vars in [&[][..], &[(HOME, "")], &[(HOME, "ada")], &[(HOME, "./ada")]] {
        assert_eq!(of(&RunArgs::default(), vars), None, "{vars:?}");
    }
}

/// A home whose name is no text cannot be told to the CLI, whose working folder is one.
#[cfg(unix)]
#[test]
fn a_home_that_is_no_text_gives_no_jobs_folder() {
    use std::os::unix::ffi::OsStringExt as _;

    let home = OsString::from_vec(b"/home/\xff".to_vec());
    assert_eq!(folder(&RunArgs::default(), |name| (name == HOME).then(|| home.clone())), None);
}

#[test]
fn a_final_path_on_a_drive_loses_windows_prefix_and_any_other_path_stays() {
    assert_eq!(plain(r"\\?\D:\Profiles\ada\.eileen\jobs"), r"D:\Profiles\ada\.eileen\jobs");
    for other in
        [r"D:\jobs", r"\\?\UNC\nas\jobs", r"\\?\Volume{0f0e}\jobs", "/home/ada/.eileen/jobs"]
    {
        assert_eq!(plain(other), other);
    }
}
