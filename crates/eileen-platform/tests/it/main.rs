//! Integration tests of the fleet's machine hash, the Linux machine-id reader and the
//! Windows path rules through the public API of `eileen-platform`. All run on every OS.

#[cfg(test)]
mod machine;
#[cfg(test)]
mod paths;
