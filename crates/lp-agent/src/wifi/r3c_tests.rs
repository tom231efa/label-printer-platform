//! Round 3 Wi-Fi Direct regression and stateful property test suites.

#[path = "r3c_permit_tests.rs"]
mod permit_tests;

#[path = "r3c_cleanup_tests.rs"]
mod cleanup_tests;

#[path = "r3c_isolation_tests.rs"]
mod isolation_tests;

#[path = "r3c_sm_windows_tests.rs"]
mod sm_windows_tests;

#[cfg(target_os = "linux")]
#[path = "r3c_sm_linux_tests.rs"]
mod sm_linux_tests;
