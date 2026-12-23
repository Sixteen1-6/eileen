//! Integration tests of `eileen-platform` through its public API: the fleet's machine hash and
//! the Linux machine-id reader (acceptance 12 of BUILD.md section 6.2), the fake machine probe
//! with its fixture machines (acceptance 13), and the path rules in Windows' and Linux's forms.
//! All run on every OS. Each module is `cfg(test)`, so clippy holds it to the test rules.

#[cfg(test)]
mod machine;
#[cfg(test)]
mod machine_probe;
#[cfg(test)]
mod paths;
