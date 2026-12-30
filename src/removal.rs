//! Local/SSH removal is a sequence of independently approved operations.
//! No lock is held while the user reads a review or chooses what to do.
use super::*;
use std::{thread, time::Duration};
use ui::trash::{Choice, Review, Step};

mod files;
mod plan;
use plan::Plan;

struct Receipt {
    plan: Plan,
    unloaded: Vec<Value>,
}

/// Only this terminal can undo its last move. Do not persist paths, prompts
/// or runtime settings, and never restore an arbitrary entry from the Trash.
#[derive(Default)]
pub(super) struct History {
    last: Option<Receipt>,
}

fn space(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.2} GB", bytes as f64 / 1e9)
    } else if bytes >= 1_000_000 {
        format!("{:.2} MB", bytes as f64 / 1e6)
    } else {
        format!("{bytes} B")
    }
}

fn label(model: &Value) -> String {
    let name = clean(field(model, "modelKey"));
    let quant = clean(field(&model["quantization"], "name"));
    if quant.is_empty() {
        name
    } else {
        format!("{name}  ·  {quant}")
    }
}

fn removal_review(plan: &Plan, step: Step, unloaded: bool) -> Review {
    let mut view = Review::new(step, &label(&plan.model));
    if unloaded && step == Step::Choose {
        view.detail(tr!(unloaded));
    }
    if plan.hub {
        view.detail(tr!(hub_weights));
    }
    view.detail(plan.dir.display().to_string());
    let (unique, shared) = plan.snapshot.sizes();
    view.detail(tr!(reclaim_disk, space(unique)));
    if shared > 0 {
        view.hint(tr!(shared_size, space(shared)));
    }
    if step == Step::Choose {
        view.hint(tr!(trash_delay));
    }
    view
}

fn instance_review(plan: &Plan, step: Step, instances: &[Value]) -> Review {
    let mut view = Review::new(step, &label(&plan.model));
    for m in instances {
        let id = clean(field(m, "identifier"));
        let settings = format!(
            "{} {}  ×{}",
            tr!(length),
            number(&m["contextLength"]),
            number(&m["parallel"])
        );
        if step == Step::Unload {
            view.detail(format!("{id}   {settings}   {}", activity::state(m)));
        } else {
            view.detail(format!("{id}   {settings}"));
        }
    }
    view.hint(if step == Step::Unload {
        tr!(unload_note)
    } else {
        tr!(reload_note)
    });
    view
}

fn unload_group(
    t: &mut Screen,
    plan: &Plan,
    ticket: guard::Ticket,
    targets: &[Value],
    mut expected: Vec<Value>,
) -> Result<()> {
    let mut writer = ticket.acquire()?;
    for old in targets {
        ui::busy(t, tr!(unloading), field(old, "identifier"))?;
        let after = transaction::release(&mut writer, old, false, Some(&expected), || {
            plan.verify()?;
            let live = loaded()?;
            if !transaction::unchanged(&expected, &live) {
                return Err(tr!(changed).into());
            }
            // Do not start unloading an idle sibling while another is busy.
            for row in plan.instances(&live)? {
                idle(&row)?;
            }
            Ok(())
        })?;
        expected.retain(|row| row["identifier"] != old["identifier"]);
        if !transaction::unchanged(&expected, &after) {
            return Err(tr!(changed).into());
        }
    }
    thread::sleep(transaction::SETTLE);
    plan.verify()?;
    plan.require_unloaded()
}

impl History {
    pub(super) fn can_undo(&self) -> bool {
        self.last.is_some()
    }

    pub fn remove(&mut self, t: &mut Screen, m: &Value) -> Result<()> {
        let mut ticket = guard::Scope::Local.prepare()?;
        ui::busy(t, tr!(checking), &label(m))?;
        // Validate files before suggesting an unload. A protected folder
        // should never cost a user the current runtime or its prompt cache.
        let plan = Plan::read(m)?;
        transaction::check_model(&connection::installed()?, m)?;
        let active = loaded()?;
        let targets = plan.instances(&active)?;
        if !targets.is_empty() {
            for x in &targets {
                safe_arg(field(x, "identifier"))?;
                idle(x)?;
            }
            if instance_review(&plan, Step::Unload, &targets).ask(t)? != Choice::Primary {
                return Ok(());
            }
            unload_group(t, &plan, ticket, &targets, active)
                .map_err(|e| format!("{e}\n{}", tr!(unload_interrupted)))?;
            ticket = guard::Scope::Local.prepare()?;
        }
        let erase = match removal_review(&plan, Step::Choose, !targets.is_empty()).ask(t)? {
            Choice::Cancel => return Ok(()),
            Choice::Primary => false,
            Choice::Delete => {
                if removal_review(&plan, Step::Erase, false).ask(t)? != Choice::Primary {
                    return Ok(());
                }
                true
            }
        };
        let path = plan.dir.display().to_string();
        ui::busy(t, tr!(checking), &path)?;
        let mut writer = ticket.acquire()?;
        plan.require_unloaded()?;
        thread::sleep(transaction::SETTLE);
        plan.verify()?;
        plan.require_unloaded()?;
        if !erase {
            ui::busy(t, tr!(trash_moving), &path)?;
        }
        plan.verify_files()?;
        writer.mark()?;
        if erase {
            files::erase(&plan)?;
            drop(writer);
            return ui::notice(t, tr!(erased), &path);
        }
        files::trash(&plan)?;
        self.last = Some(Receipt {
            plan,
            unloaded: targets,
        });
        drop(writer);
        if ui::trash::moved(t, &path)? {
            self.undo(t)?;
        }
        Ok(())
    }

    pub fn undo(&mut self, t: &mut Screen) -> Result<()> {
        let Some(receipt) = &self.last else {
            return ui::notice(t, tr!(undo_trash), tr!(nothing_to_undo));
        };
        let plan = &receipt.plan;
        let ticket = guard::Scope::Local.prepare()?;
        let path = plan.dir.display().to_string();
        let mut view = Review::new(Step::Undo, &label(&plan.model));
        view.detail(path.clone());
        if view.ask(t)? != Choice::Primary {
            return Ok(());
        }
        ui::busy(t, tr!(restore_files), &path)?;
        let mut writer = ticket.acquire()?;
        files::undo(plan, &mut writer)?;
        drop(writer);
        let receipt = self.last.take().unwrap();
        if receipt.unloaded.is_empty() {
            return ui::notice(t, tr!(files_restored), &path);
        }
        // A failed re-load never rolls back the file restore.
        match receipt.offer_reload(t) {
            Ok(false) => Ok(()),
            Ok(true) => ui::notice(t, tr!(loaded_ok), &path),
            Err(e) => ui::notice(
                t,
                tr!(files_restored),
                &format!("{}\n{e}\n{path}", tr!(reload_skipped)),
            ),
        }
    }
}

impl Receipt {
    fn offer_reload(&self, t: &mut Screen) -> Result<bool> {
        let ticket = guard::Scope::Local.prepare()?;
        for old in &self.unloaded {
            for key in ["contextLength", "parallel"] {
                if old[key]
                    .as_u64()
                    .is_none_or(|n| n == 0 || n > u32::MAX.into())
                {
                    return Err(tr!(previous).into());
                }
            }
        }
        let mut expected = loaded()?;
        if !self.plan.instances(&expected)?.is_empty() {
            return Err(tr!(already_loaded).into());
        }
        if instance_review(&self.plan, Step::Reload, &self.unloaded).ask(t)? != Choice::Primary {
            return Ok(false);
        }
        let mut writer = ticket.acquire()?;
        let m = &self.plan.model;
        ui::busy(t, tr!(checking), &label(m))?;
        // Indexing after an atomic move can lag. Never fall back to loading
        // a different quantization with the same short key.
        for _ in 0..5 {
            if self.plan.verify().is_ok() {
                break;
            }
            thread::sleep(Duration::from_millis(400));
        }
        self.plan.verify()?;
        for old in &self.unloaded {
            let id = safe_arg(field(old, "identifier"))?;
            if expected.iter().any(|x| x["identifier"] == id) {
                return Err(tr!(changed).into());
            }
            let ctx = old["contextLength"].as_u64().ok_or(tr!(previous))?;
            let parallel = old["parallel"].as_u64().ok_or(tr!(previous))?;
            ui::busy(t, tr!(estimating), id)?;
            estimate::Estimate::get(m, ctx, parallel)?.check_restore()?;
            let mut cmd = load_cmd(m, ctx, parallel, id)?;
            transaction::with_ttl(&mut cmd, old);
            self.plan.verify()?;
            if !transaction::unchanged(&expected, &loaded()?) {
                return Err(tr!(changed).into());
            }
            ui::busy(t, tr!(loading), id)?;
            self.plan.verify_files()?;
            writer.mark()?;
            execute(&mut cmd)?;
            let after = loaded()?;
            if !transaction::verify_addition(&expected, &after, m, id, Some(ctx), Some(parallel)) {
                return Err(tr!(verify_load).into());
            }
            expected = after;
        }
        Ok(true)
    }
}
