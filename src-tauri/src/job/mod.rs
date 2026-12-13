//! 一次性运行的状态机、脚本契约和单动作执行器。

pub mod context;
#[cfg(windows)]
pub mod execute;
pub mod state;
