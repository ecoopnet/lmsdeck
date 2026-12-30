//! Optimistic checks for changes made outside lmsdeck. Never assume that a
//! successful command owns an instance just because the model key matches.
use super::*;
use guard::Writer;
use std::{thread, time::Duration};

pub(super) const SETTLE: Duration = Duration::from_millis(300);

// Exclude live counters (queue, tokens, TTL remaining, etc.). Include stable
// runtime identifiers and load settings when the backend supplies them.
fn same_instance(a: &Value, b: &Value) -> bool {
    [
        "identifier",
        "modelKey",
        "indexedModelIdentifier",
        "path",
        "type",
        "parallel",
        "contextLength",
        "ttlMs",
        "loadConfig",
        "config",
        "instanceId",
        "instanceReference",
        "loadedAt",
        "gpuOffload",
    ]
    .iter()
    .all(|key| a[*key] == b[*key])
}

pub fn unchanged(expected: &[Value], actual: &[Value]) -> bool {
    // Both inputs have unique identifiers (checked by the CLI and REST decoders).
    expected.len() == actual.len()
        && expected
            .iter()
            .all(|x| actual.iter().any(|y| same_instance(x, y)))
}

fn require_state(expected: &[Value], actual: &[Value]) -> Result<()> {
    if !unchanged(expected, actual) {
        return Err(tr!(changed).into());
    }
    Ok(())
}

fn checked<'a>(m: &Value, active: &'a [Value]) -> Result<&'a Value> {
    let id = safe_arg(field(m, "identifier"))?;
    let x = active
        .iter()
        .find(|x| x["identifier"] == id)
        .ok_or(tr!(gone))?;
    if !same_instance(m, x) {
        return Err(tr!(changed).into());
    }
    Ok(x)
}

pub fn current(m: &Value) -> Result<Value> {
    Ok(checked(m, &loaded()?)?.clone())
}

pub fn absent(m: &Value, active: &[Value]) -> bool {
    !active
        .iter()
        .any(|x| same(x, m) || x["modelKey"] == m["modelKey"] || x["identifier"] == m["modelKey"])
}

fn peers(expected: &[Value], removed: &Value) -> Vec<Value> {
    expected
        .iter()
        .filter(|v| v["identifier"] != removed["identifier"])
        .cloned()
        .collect()
}

pub fn released(before: &[Value], after: &[Value], removed: &Value) -> bool {
    // Do not mistake a new JIT instance with a different ID for success.
    !after.iter().any(|x| {
        x["identifier"] == removed["identifier"]
            || (same(x, removed) && !before.iter().any(|y| same_instance(x, y)))
    })
}

fn check_release(before: &[Value], removed: &Value) -> Result<Vec<Value>> {
    let active = loaded().map_err(|_| tr!(unload_failed))?;
    if !released(before, &active, removed) {
        return Err(tr!(unload_failed).into());
    }
    Ok(active)
}

pub(super) fn release(
    writer: &mut Writer,
    m: &Value,
    force: bool,
    expected: Option<&[Value]>,
    validate: impl FnOnce() -> Result<()>,
) -> Result<Vec<Value>> {
    let mut cmd = lms()?;
    cmd.args(["unload", safe_arg(field(m, "identifier"))?]);
    let inspect = || -> Result<Vec<Value>> {
        let live = loaded()?;
        if let Some(expected) = expected {
            require_state(expected, &live)?;
        }
        let instance = checked(m, &live)?;
        if !force {
            idle(instance)?;
        }
        Ok(live)
    };
    inspect()?;
    // Observe both sides of a short quiet interval. Force skips the idle
    // condition only; it must still reject an instance that was replaced.
    thread::sleep(SETTLE);
    // Re-read the selected variant as late as possible before freeing the old one.
    validate()?;
    let live = inspect()?;
    writer.mark()?;
    execute(&mut cmd)?;
    check_release(&live, m)
}

pub fn unload(ticket: guard::Ticket, m: &Value, force: bool) -> Result<()> {
    let mut writer = ticket.acquire()?;
    let remaining = release(&mut writer, m, force, None, || Ok(()))?;
    thread::sleep(SETTLE);
    check_release(&remaining, m)?;
    Ok(())
}

// "lms load" selects by key. A duplicate key or a changed concrete variant
// makes the reviewed command unsafe even if the file still has the same name.
pub(super) fn check_model(inventory: &[Value], selected: &Value) -> Result<()> {
    let mut matches = inventory
        .iter()
        .filter(|m| m["modelKey"] == selected["modelKey"]);
    let now = matches.next().ok_or(tr!(selection))?;
    if matches.next().is_some()
        || [
            "type",
            "path",
            "indexedModelIdentifier",
            "sizeBytes",
            "maxContextLength",
            "format",
            "quantization",
            "architecture",
            "publisher",
        ]
        .iter()
        .any(|k| now[*k] != selected[*k])
    {
        return Err(tr!(selection).into());
    }
    Ok(())
}

// The catalog and the active list can expose different fields. Every
// concrete identifier they have in common must agree.
fn matches_model(instance: &Value, model: &Value) -> bool {
    instance["modelKey"] == model["modelKey"]
        && ["indexedModelIdentifier", "path"].iter().all(|key| {
            let (a, b) = (field(instance, key), field(model, key));
            a.is_empty() || b.is_empty() || a == b
        })
}

pub fn verify_addition(
    before: &[Value],
    after: &[Value],
    model: &Value,
    id: &str,
    ctx: Option<u64>,
    parallel: Option<u64>,
) -> bool {
    let mut added = after
        .iter()
        .filter(|v| !before.iter().any(|x| x["identifier"] == v["identifier"]));
    let Some(instance) = added.next() else {
        return false;
    };
    added.next().is_none()
        && matches_model(instance, model)
        && !matches!(
            field(instance, "status"),
            "loading" | "unloading" | "failed" | "error"
        )
        && (id.is_empty() || instance["identifier"] == id)
        && ctx.is_none_or(|n| instance["contextLength"] == n)
        && parallel.is_none_or(|n| instance["parallel"] == n)
        && unchanged(before, &peers(after, instance))
}

pub(super) fn with_ttl(cmd: &mut Command, old: &Value) {
    if let Some(ms) = old["ttlMs"].as_u64().filter(|ms| *ms >= 1000) {
        cmd.args(["--ttl", &(ms / 1000).to_string()]);
    }
}

pub struct LoadPlan<'a> {
    pub model: &'a Value,
    pub old: Option<&'a Value>,
    pub ctx: u64,
    pub parallel: u64,
    pub ambiguous: bool,
    pub catalog: &'a Catalog,
}

impl LoadPlan<'_> {
    fn original(&self, old: &Value) -> Result<&Value> {
        self.catalog
            .models
            .iter()
            .find(|m| matches_model(old, m))
            .ok_or_else(|| tr!(previous).into())
    }

    fn validate(&self) -> Result<()> {
        let available = connection::installed()?;
        check_model(&available, self.model)?;
        if let Some(old) = self.old {
            check_model(&available, self.original(old)?)?;
        }
        Ok(())
    }

    fn restore(&self, t: &mut Screen, old: &Value, remaining: &[Value]) -> Result<()> {
        // Only restore after a failed command, never an uncertain post-check.
        // A separate GUI/JIT load can arrive while estimating the old model.
        require_state(remaining, &loaded()?)?;
        let id = safe_arg(field(old, "identifier"))?;
        let ctx = old["contextLength"].as_u64().ok_or(tr!(previous))?;
        let parallel = old["parallel"].as_u64().ok_or(tr!(previous))?;
        let mut restore = load_cmd(old, ctx, parallel, id)?;
        with_ttl(&mut restore, old);
        ui::busy(t, tr!(restoring), id)?;
        estimate::Estimate::get(old, ctx, parallel)?.check_restore()?;
        thread::sleep(SETTLE);
        check_model(&connection::installed()?, self.original(old)?)?;
        require_state(remaining, &loaded()?)?;
        execute(&mut restore)?;
        if !verify_addition(remaining, &loaded()?, old, id, Some(ctx), Some(parallel)) {
            return Err(tr!(verify_load).into());
        }
        Ok(())
    }

    pub fn apply(&self, t: &mut Screen, ticket: guard::Ticket) -> Result<()> {
        let mut writer = ticket.acquire()?;
        let prior = self.old.filter(|old| same(old, self.model));
        let id = prior.map(|p| field(p, "identifier")).unwrap_or("");
        let mut cmd = load_cmd(self.model, self.ctx, self.parallel, id)?;
        if let Some(p) = prior {
            with_ttl(&mut cmd, p);
        }
        ui::busy(t, tr!(checking), field(self.model, "modelKey"))?;
        if self.ambiguous {
            let check = estimate::Estimate::get(self.model, self.ctx, self.parallel)?;
            if !check.success || !check.ambiguous {
                return Err(tr!(selection).into());
            }
            cmd.arg("--yes");
        }
        let initial = &self.catalog.active;
        if prior.is_none() && !absent(self.model, initial) {
            return Err(tr!(already_loaded).into());
        }
        let remaining = if let Some(old) = self.old {
            ui::busy(t, tr!(unloading_old), field(old, "identifier"))?;
            let expected = peers(initial, old);
            let after = release(&mut writer, old, false, Some(initial), || self.validate())?;
            if !unchanged(&expected, &after) {
                return Err(tr!(switch_interrupted).into());
            }
            thread::sleep(SETTLE);
            self.validate().map_err(|_| tr!(switch_interrupted))?;
            expected
        } else {
            require_state(initial, &loaded()?)?;
            self.validate()?;
            initial.clone()
        };

        ui::busy(t, tr!(loading), field(self.model, "modelKey"))?;
        // The last check is deliberately AFTER any slow estimate or index read.
        let live = loaded().map_err(|_| {
            if self.old.is_some() {
                tr!(switch_interrupted)
            } else {
                tr!(no_status)
            }
        })?;
        if self.old.is_some() {
            if !unchanged(&remaining, &live) {
                return Err(tr!(switch_interrupted).into());
            }
        } else {
            require_state(&remaining, &live)?;
            writer.mark()?;
        }
        if let Err(e) = execute(&mut cmd) {
            if let Some(p) = self.old {
                return match self.restore(t, p, &remaining) {
                    Ok(()) => Err(tr!(restored, e = e).into()),
                    Err(reason) => Err(tr!(restore_failed, e = e, reason = reason).into()),
                };
            }
            return Err(e);
        }
        if !verify_addition(
            &remaining,
            &loaded().map_err(|_| tr!(verify_load))?,
            self.model,
            id,
            Some(self.ctx),
            Some(self.parallel),
        ) {
            return Err(tr!(verify_load).into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn active(id: &str) -> Value {
        json!({"identifier":id,"modelKey":"alpha","path":"a/one","indexedModelIdentifier":"v1",
               "contextLength":4096,"parallel":1,"status":"idle","queued":0})
    }

    #[test]
    fn state_tracks_topology_not_activity() {
        let a = active("one");
        let b = active("two");
        let mut busy = b.clone();
        busy["status"] = json!("generating");
        busy["queued"] = json!(3);
        busy["ttlRemainingMs"] = json!(50);
        assert!(unchanged(
            &[a.clone(), b.clone()],
            &[busy.clone(), a.clone()]
        ));
        assert!(idle(&busy).is_err());
        assert!(!unchanged(&[a.clone(), b], std::slice::from_ref(&a)));
        for key in [
            "instanceId",
            "loadedAt",
            "identifier",
            "path",
            "modelKey",
            "indexedModelIdentifier",
            "config",
            "loadConfig",
            "contextLength",
            "parallel",
            "ttlMs",
            "gpuOffload",
        ] {
            let mut changed = a.clone();
            changed[key] = json!(42);
            assert!(!same_instance(&a, &changed), "{key}");
        }
    }

    #[test]
    fn addition_requires_one_specific_new_instance_and_unchanged_peers() {
        let added = active("new");
        let peer = active("old");
        let check = |after: &[Value]| {
            verify_addition(
                std::slice::from_ref(&peer),
                after,
                &added,
                "new",
                Some(4096),
                Some(1),
            )
        };
        assert!(check(&[added.clone(), peer.clone()]));
        assert!(!check(std::slice::from_ref(&peer)));
        assert!(!check(std::slice::from_ref(&added)));
        assert!(!check(&[peer.clone(), added.clone(), active("extra")]));
        for (key, value) in [
            ("identifier", json!("other")),
            ("status", json!("loading")),
            ("path", json!("a/two")),
            ("parallel", json!(2)),
            ("contextLength", json!(8192)),
        ] {
            let mut other = added.clone();
            other[key] = value;
            assert!(!check(&[peer.clone(), other]), "{key}");
        }
        let mut changed = peer.clone();
        changed["parallel"] = json!(2);
        assert!(!check(&[changed, added.clone()]));
    }

    #[test]
    fn release_allows_a_preexisting_sibling_but_not_a_jit_replacement() {
        let removed = active("one");
        let sibling = active("two");
        let before = [removed.clone(), sibling.clone()];
        assert!(released(&before, &[sibling], &removed));
        assert!(!released(&before, &before, &removed));
        assert!(!released(&before, &[active("new")], &removed));
        assert!(!released(
            &before,
            &[json!({"identifier":"one","modelKey":"beta"})],
            &removed
        ));
    }

    #[test]
    fn ambiguous_or_changed_selection_is_rejected() {
        let model = active("alias");
        let mut other = model.clone();
        other["path"] = json!("a/two");
        assert!(check_model(std::slice::from_ref(&model), &model).is_ok());
        assert!(check_model(&[], &model).is_err());
        assert!(check_model(std::slice::from_ref(&other), &model).is_err());
        assert!(check_model(&[model.clone(), other], &model).is_err());
        assert!(!absent(
            &model,
            &[json!({"identifier":"alias","modelKey":"alpha","path":"a/two"})]
        ));
        assert!(!absent(
            &model,
            &[json!({"identifier":"alpha","modelKey":"other"})]
        ));
    }
}
