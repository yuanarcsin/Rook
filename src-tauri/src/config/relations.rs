//! 配置引用校验与索引。就绪和成功关系共用环路检查。

use std::collections::{BTreeMap, BTreeSet};

use super::{HealthKind, TaskConfig, TaskKind, TriggerKind};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RelationIndex {
    /// 上游任务 ID → 下游任务 ID（配置顺序）。
    pub downstreams: BTreeMap<String, Vec<String>>,
    /// 常驻服务 ID → 接收业务成功回执的任务 ID。
    pub service_downstreams: BTreeMap<String, Vec<String>>,
    /// 下游任务 ID → 上游任务 ID。
    pub upstream: BTreeMap<String, String>,
    /// 等待任务 ID → 就绪服务 ID。
    pub requires: BTreeMap<String, String>,
}

impl RelationIndex {
    pub(super) fn build(tasks: &[TaskConfig], mut error: impl FnMut(usize, &str, String)) -> Self {
        let by_id: BTreeMap<_, _> = tasks
            .iter()
            .enumerate()
            .map(|(index, task)| (task.id.as_str(), index))
            .collect();
        let mut relations = Self::default();
        for (index, task) in tasks.iter().enumerate() {
            if task.kind == TaskKind::Service && task.trigger.kind != TriggerKind::Manual {
                error(index, "trigger.type", "自动 job 触发器只适用于 job".into());
            }
            if task.kind == TaskKind::Job
                && task.trigger.kind == TriggerKind::WindowEnter
                && (!task.schedule.enabled || !task.schedule.has_windows())
            {
                error(
                    index,
                    "trigger.type",
                    "window_enter 要求启用任务运行时段".into(),
                );
            }
            if matches!(
                task.trigger.kind,
                TriggerKind::AfterSuccess | TriggerKind::AfterServiceSuccess
            ) && let Some(target) = task.trigger.task.as_deref().filter(|id| !id.is_empty())
            {
                match by_id.get(target).map(|&i| &tasks[i]) {
                    _ if target == task.id => {
                        error(index, "trigger.task", format!("任务 {target} 不能订阅自身"));
                    }
                    None => error(index, "trigger.task", format!("找不到上游任务 {target}")),
                    Some(parent)
                        if task.trigger.kind == TriggerKind::AfterSuccess
                            && parent.kind != TaskKind::Job =>
                    {
                        error(
                            index,
                            "trigger.task",
                            format!("上游任务 {target} 必须是 job"),
                        );
                    }
                    Some(parent)
                        if task.trigger.kind == TriggerKind::AfterServiceSuccess
                            && (parent.kind != TaskKind::Service
                                || parent.health.kind != HealthKind::Heartbeat) =>
                    {
                        error(
                            index,
                            "trigger.task",
                            format!("成功回执来源 {target} 必须是使用心跳的常驻服务"),
                        );
                    }
                    Some(_) if task.kind == TaskKind::Job => {
                        relations
                            .upstream
                            .insert(task.id.clone(), target.to_owned());
                    }
                    Some(_) => {}
                }
            }
            if let Some(target) = task.requires_ready.as_deref().filter(|id| !id.is_empty()) {
                let message = match by_id.get(target).map(|&i| &tasks[i]) {
                    _ if target == task.id => Some(format!("任务 {target} 不能等待自身就绪")),
                    None => Some(format!("找不到就绪服务 {target}")),
                    Some(service) if service.kind != TaskKind::Service => {
                        Some(format!("就绪依赖 {target} 必须是 service"))
                    }
                    Some(service) if service.health.kind == HealthKind::Process => {
                        Some(format!("就绪服务 {target} 必须配置 heartbeat 或 http 探测"))
                    }
                    Some(service)
                        if task.kind == TaskKind::Service
                            && service.health.kind != HealthKind::Heartbeat =>
                    {
                        Some(format!(
                            "常驻任务的就绪来源 {target} 必须使用心跳上报业务就绪"
                        ))
                    }
                    Some(_) => {
                        relations
                            .requires
                            .insert(task.id.clone(), target.to_owned());
                        None
                    }
                };
                if let Some(message) = message {
                    error(index, "requires_ready", message);
                }
            }
        }

        for ((index, field), route) in relations.cycles(tasks, &by_id) {
            error(index, field, format!("编排存在环路：{route}"));
            let id = &tasks[index].id;
            if field == "requires_ready" {
                relations.requires.remove(id);
            } else {
                relations.upstream.remove(id);
            }
        }
        for task in tasks {
            if let Some(parent) = relations.upstream.get(&task.id) {
                let downstreams = if task.trigger.kind == TriggerKind::AfterServiceSuccess {
                    &mut relations.service_downstreams
                } else {
                    &mut relations.downstreams
                };
                downstreams
                    .entry(parent.clone())
                    .or_default()
                    .push(task.id.clone());
            }
        }
        relations
    }

    fn cycles(
        &self,
        tasks: &[TaskConfig],
        by_id: &BTreeMap<&str, usize>,
    ) -> BTreeMap<(usize, &'static str), String> {
        let fields = ["trigger.task", "requires_ready"];
        let mut errors = BTreeMap::new();
        let mut visited = BTreeSet::new();
        let mut positions = BTreeMap::new();
        for task in tasks {
            let root = task.id.as_str();
            if !visited.insert(root) {
                continue;
            }
            // (任务、下一条待检查的边、从上一任务进入时使用的字段)
            let mut stack = vec![(root, 0, "")];
            positions.insert(root, 0);
            while let Some((id, edge, _)) = stack.last_mut() {
                let owner = *id;
                let Some(&field) = fields.get(*edge) else {
                    positions.remove(owner);
                    stack.pop();
                    continue;
                };
                *edge += 1;
                let parents = if field == "requires_ready" {
                    &self.requires
                } else {
                    &self.upstream
                };
                let Some(parent) = parents.get(owner).map(String::as_str) else {
                    continue;
                };
                if let Some(&start) = positions.get(parent) {
                    let route = stack[start..]
                        .iter()
                        .map(|&(id, _, _)| id)
                        .chain([parent])
                        .collect::<Vec<_>>()
                        .join(" → ");
                    for pair in stack[start..].windows(2) {
                        errors.insert((by_id[pair[0].0], pair[1].2), route.clone());
                    }
                    errors.insert((by_id[owner], field), route);
                } else if visited.insert(parent) {
                    positions.insert(parent, stack.len());
                    stack.push((parent, 0, field));
                }
            }
        }
        errors
    }
}
