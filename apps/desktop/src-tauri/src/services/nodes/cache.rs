//! 按档案缓存上次完成的结果。进行中的状态从不写入磁盘。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use labvpn_core::{
    config::{subscription_profile_id, SubscriptionConfig},
    subscription::Catalog,
};

use super::super::{engine, subscription::profile_cache_path};
use crate::dto::{NodeStatus, SubscriptionNode};
use crate::error::CmdResult;
use crate::paths::AppPaths;

pub(super) fn path(paths: &AppPaths, sub: &SubscriptionConfig) -> CmdResult<PathBuf> {
    let id = sub
        .active_id
        .clone()
        .unwrap_or_else(|| subscription_profile_id(&sub.url));
    Ok(profile_cache_path(paths, &id)?.with_extension("delays.json"))
}

pub(super) fn read(path: Option<&Path>, catalog: &Catalog) -> Vec<SubscriptionNode> {
    let saved = path
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|bytes| serde_json::from_slice::<Vec<SubscriptionNode>>(&bytes).ok())
        .unwrap_or_default();
    let mut by_name: HashMap<_, _> = saved.into_iter().map(|n| (n.name.clone(), n)).collect();
    catalog
        .nodes
        .iter()
        .map(|(name, protocol)| {
            let mut node = by_name.remove(name).unwrap_or_else(|| SubscriptionNode {
                name: name.clone(),
                protocol: protocol.clone(),
                status: NodeStatus::Unknown,
                delay: None,
                tested_at: None,
            });
            node.protocol.clone_from(protocol);
            node
        })
        .collect()
}

pub(super) fn save(path: &Path, nodes: &[SubscriptionNode]) -> CmdResult<()> {
    let temp = path.with_extension("json.tmp");
    let finished: Vec<_> = nodes
        .iter()
        .filter(|n| {
            matches!(
                n.status,
                NodeStatus::Ok | NodeStatus::Timeout | NodeStatus::Error
            )
        })
        .collect();
    engine::write_private_file(&temp, &serde_json::to_vec(&finished)?, true)?;
    std::fs::rename(temp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use labvpn_core::subscription::prepare;

    #[test]
    fn persisted_results_follow_names_across_reordering_and_pruning() {
        let path = std::env::temp_dir().join(format!("{}.json", uuid::Uuid::new_v4()));
        let catalog = |names: &[&str]| {
            Catalog::from_profile(
                &prepare(&format!(
                    "proxies:\n{}",
                    names
                        .iter()
                        .map(|name| format!(" - {{name: '{name}', type: ss}}\n"))
                        .collect::<String>()
                ))
                .unwrap(),
            )
            .unwrap()
        };
        let mut nodes = read(None, &catalog(&["A", "B", "C"]));
        nodes[0].status = NodeStatus::Testing;
        nodes[1].status = NodeStatus::Ok;
        nodes[1].delay = Some(42);
        nodes[1].tested_at = Some("2026-12-30T00:00:00Z".into());
        nodes[2].status = NodeStatus::Timeout;
        save(&path, &nodes).unwrap();
        let restored = read(Some(&path), &catalog(&["B", "A"]));
        assert_eq!(restored[0].delay, Some(42));
        assert_eq!(restored[1].status, NodeStatus::Unknown);
        save(&path, &restored).unwrap();
        assert_eq!(
            read(Some(&path), &catalog(&["C"]))[0].status,
            NodeStatus::Unknown
        );
        std::fs::remove_file(path).unwrap();
    }
}
