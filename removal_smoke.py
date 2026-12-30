"""Exercise the removal path with hub_smoke.py's test-only native Trash."""
import contextlib
import json
import os
from pathlib import Path
import sys
import tempfile

from concurrency_smoke import BINARY, screen

# Never run the Trash fixtures against a production binary.
if BINARY != Path("target/hub-smoke/release/lmsdeck").resolve():
    raise SystemExit("Run python3 hub_smoke.py to build the isolated test binary.")

CLI = r"""#!/usr/bin/env python3
import json,os,sys
from pathlib import Path
root=Path(os.environ['HOME'])/'.lmstudio'
os.chdir(root)
op,*args=sys.argv[1:]
models=json.loads(Path('models.json').read_text())
ps=Path('active.json')
active=json.loads(ps.read_text())
def log(line):
    with open('log','a') as out:
        print(line,file=out)
def update(rows):
    ps.write_text(json.dumps(rows))
if op=='ls':
    print(json.dumps(models))
elif op=='ps':
    if Path('during-stage').exists() and list(Path('models').glob('.lmsdeck-delete-*')):
        active=[dict(models[0],identifier='jit',status='generating',queued=1)]
        update(active)
    print(json.dumps(active))
    # Swap the file after the final ps used to authorize a move, keeping
    # both its name and size. The late filesystem check must detect it.
    if Path('swap-now').exists():
        Path('swap-now').unlink()
        model=Path('models/vendor/alpha-GGUF/alpha-Q4.gguf')
        model.rename('previous')
        model.write_bytes(b'other')
    elif Path('swap-next').exists():
        Path('swap-next').rename('swap-now')
    if Path('opencode').exists():
        Path('opencode').unlink()
        active[-1].update(status='generating',queued=2)
        update(active)
elif op=='unload':
    assert len(args)==1 and args[0].startswith('session-')
    before=next(x for x in active if x['identifier']==args[0])
    assert before['status']=='idle' and before['queued']==0
    log('unload '+args[0])
    if Path('unload-error').exists():
        sys.exit(1)
    active.remove(before)
    if Path('jit').exists():
        active.append(dict(before,identifier='gui'))
    update(active)
elif op=='load' and '--estimate-only' in args:
    print('Estimated GPU Memory: 2.0 GiB')
    print('Estimated Total Memory: 2.0 GiB')
    print('Estimate: This model will fail to load.' if Path('too-big').exists()
          else 'Estimate: This model may be loaded based on your resource guardrails settings.')
elif op=='load':
    assert args[0]==models[0]['modelKey']
    def arg(k):
        return args[args.index(k)+1]
    ident=arg('--identifier')
    assert ident.startswith('session-')
    log('load '+ident)
    active.append(dict(models[0],identifier=ident,contextLength=int(arg('-c')),
                       parallel=int(arg('--parallel')),status='idle',queued=0,
                       ttlMs=int(arg('--ttl'))*1000))
    update(active)
else:
    sys.exit(7)
"""


class Fixture:
    def __init__(self, home, instances, hub):
        self.home = home
        self.root = home / ".lmstudio"
        self.dir = self.root / "models/vendor/alpha-GGUF"
        self.dir.mkdir(parents=True)
        self.first = self.dir / "alpha-Q4.gguf"
        self.first.write_bytes(b"model")
        self.shared = self.dir / "mmproj.gguf"
        self.shared.write_bytes(b"image-data")
        self.peer = self.dir.parent / "beta-GGUF"
        self.peer.mkdir()
        self.link = self.peer / self.shared.name
        os.link(self.shared, self.link)
        self.peer_file = self.peer / "beta-Q8.gguf"
        self.peer_file.write_bytes(b"other")
        relative = "vendor/alpha-GGUF/alpha-Q4.gguf"
        self.entry = dict(domain="llm", sourceDirectoryType="user",
                          indexedModelIdentifier=relative,
                          defaultIdentifier="alpha", sizeBytes=15, quant=dict(name="Q4"),
                          entryPoint=dict(relPath=relative, absPath=str(self.first)),
                          containingDirAbsolutePath=str(self.dir),
                          selfFiles=[dict(absPath=str(p), sizeBytes=p.stat().st_size)
                                     for p in (self.shared, self.first)])
        self.alias = dict(self.entry, sourceDirectoryType="hub",
                          originalIndexedModelIdentifier=relative,
                          containingDirAbsolutePath=str(self.root/"hub/models/author/alpha"),
                          concreteModelDirAbsolutePath=str(self.dir),
                          indexedModelIdentifier="author/alpha",defaultIdentifier="author/alpha",
                          sizeBytes=105, selfFiles=[])
        self.index = self.root / ".internal/model-index-cache.json"
        self.index.parent.mkdir()
        self.write_index([self.entry, self.alias] if hub else [self.entry])
        self.name = "author/alpha" if hub else "alpha"
        path = "author/alpha" if hub else relative
        self.model = dict(type="llm",modelKey=self.name,path=path,indexedModelIdentifier=path,
                          sizeBytes=105 if hub else 15,quantization=dict(name="Q4"))
        (self.root / "models.json").write_text(json.dumps([self.model]))
        self.active = self.root / "active.json"
        self.initial = [dict(self.model, identifier=f"session-{i}",parallel=i+1,
                             contextLength=4096*(i+1),queued=0,status="idle",ttlMs=60000)
                        for i in range(instances)]
        self.ps(self.initial)
        self.log = self.root / "log"
        self.log.touch()
        self.flag("removal-fixture")
        fake = home / "lms"
        fake.write_text(CLI)
        fake.chmod(0o700)
        self.env = dict(HOME=str(home), TERM="xterm-256color", LANG="en_US.UTF-8",
                        PATH="/usr/bin:/bin", LMSDECK_LMS=str(fake))
        self.bin = home / (".Trash" if sys.platform == "darwin" else ".local/share/Trash/files")
        self.trashed = self.bin / "alpha-2"

    def write_index(self, items):
        self.index.write_text(json.dumps(dict(models=items)))

    def ps(self, active):
        self.active.write_text(json.dumps(active))

    def flag(self, key):
        (self.root / key).touch()

    def expect(self, actions):
        assert self.log.read_text().splitlines()==actions, self.log.read_text()
        assert self.link.read_bytes()==b"image-data" and self.peer_file.read_bytes()==b"other"
        assert not list(self.dir.parent.parent.glob(".lmsdeck-delete-*"))

    def intact(self):
        assert self.first.read_bytes()==b"model" and self.shared.samefile(self.link)


@contextlib.contextmanager
def use(instances=0, hub=False, ssh=False):
    with tempfile.TemporaryDirectory() as temp:
        test = Fixture(Path(temp).resolve(), instances, hub)
        args = ()
        if ssh:
            # Run the actual remote shell command with fake ssh and a temporary HOME.
            fake = test.home / "ssh"
            fake.write_text('#!/bin/sh\n[ "$1" = "-t" ] && [ "$3" = modelhost ] || exit 1\nexec sh -c "$4"\n')
            fake.chmod(0o700)
            (test.home/"lmsdeck").symlink_to(BINARY)
            test.env.update(PATH=str(test.home)+":/usr/bin:/bin")
            args=("--ssh","modelhost")
        with screen(test.env,*args) as ui:
            yield test,ui


YES="\t\r"
DELETE="\t\t\r"
MENU="q Quit"
REVIEW="Shared data kept  10 B"
MOVED="Moved to Trash"


def unload_and_restore():
    with use(2, hub=True, ssh=True) as (f,ui):
        ui.step("d","Unload first")
        ui.step("", "session-1")
        ui.step("\r",MENU)
        f.expect([])
        assert json.loads(f.active.read_text())==f.initial
        ui.step("d","Unload first")
        ui.step(YES,REVIEW)
        ui.step("", "Estimated space to reclaim  5 B")
        ui.step("", "Hub alias")
        assert json.loads(f.active.read_text())==[]
        f.intact()
        ui.step(YES,MOVED)
        ui.step("", "z Undo last move")
        assert not f.dir.exists() and (f.trashed/f.first.name).read_bytes()==b"model"
        f.expect(["unload session-0","unload session-1","trash"])
        ui.step("z","Restore files")
        ui.step(YES,"Reload with the listed")
        f.intact()
        assert not f.trashed.exists() and not (f.bin.parent/"info/alpha-2.trashinfo").exists()
        ui.step(YES,"Model loaded and verified")
        assert json.loads(f.active.read_text())==f.initial
        f.expect(["unload session-0","unload session-1","trash","load session-0","load session-1"])
        ui.step("\r",MENU)
        ui.step("z","No move to Trash")
    print("PASS  SSH / Hub alias / two named instances / shared files / Trash / undo / settings and TTL")


def choices():
    with use(1) as (f,ui):
        ui.step("d","Unload first")
        ui.step(YES,REVIEW)
        ui.step("\x1b",MENU)
        f.expect(["unload session-0"])
        f.intact()
        assert json.loads(f.active.read_text())==[]
    with use() as (f,ui):
        ui.step("d",REVIEW)
        ui.step(DELETE,"Skips Trash. No undo.")
        ui.step("\r",MENU)
        ui.step("d",REVIEW)
        ui.step(DELETE,"Skips Trash. No undo.")
        ui.step("\x1b[200~\t\r\x1b[201~\r",MENU)
        f.expect([])
        f.intact()
        ui.step("d",REVIEW)
        ui.step(DELETE,"Skips Trash. No undo.")
        ui.step(YES,"Permanently deleted")
        assert not f.dir.exists() and not f.trashed.exists()
        f.expect([])
        ui.step("\r",MENU)
        ui.step("z","No move to Trash")
    print("PASS  cancel after unload / second confirmation / paste ignored / only selected folder deleted")


def interrupts():
    for flag,reason in [("opencode","Unload blocked"),("jit","Could not confirm"),("unload-error","Files were kept")]:
        with use(1) as (f,ui):
            ui.step("d","Unload first")
            f.flag(flag)
            ui.step(YES,reason)
            f.expect([] if flag=="opencode" else ["unload session-0"])
            f.intact()
    for change in [dict(status="generating"),dict(queued=2),dict(queued=None)]:
        with use(2) as (f,ui):
            f.ps([f.initial[0],dict(f.initial[1],**change)])
            ui.step("d","Unload blocked")
            f.expect([])
            f.intact()
    with use(hub=True) as (f,ui):
        ui.step("d",REVIEW)
        ui.step(DELETE,"Skips Trash. No undo.")
        f.flag("during-stage")
        ui.step(YES,"model is in use again")
        f.expect([])
        f.intact()
    with use(hub=True) as (f,ui):
        ui.step("d",REVIEW)
        ui.step(DELETE,"Skips Trash. No undo.")
        f.write_index([f.entry,dict(f.alias,originalIndexedModelIdentifier="other")])
        ui.step(YES,"Cannot match")
        f.expect([])
        f.intact()
    with use(1) as (f,ui):
        ui.step("d","Unload first")
        (f.dir/"unexpected").touch()
        ui.step(YES,"Folder protected")
        f.expect([])
        f.intact()
    print("PASS  OpenCode / busy and unknown / JIT / failed unload / GUI race during deletion / changed alias / unverified file")


def undo_guards():
    with use() as (f,ui):
        f.flag("fail-trash")
        ui.step("d",REVIEW)
        ui.step(YES,"Operation failed")
        f.expect([])
        f.intact()
    with use() as (f,ui):
        ui.step("d",REVIEW)
        ui.step(YES,MOVED)
        ui.step("\r",MENU)
        f.dir.mkdir()
        ui.step("z","Restore files")
        ui.step(YES,"Nothing was overwritten")
        assert not list(f.dir.iterdir())
        f.dir.rmdir()
        ui.step("\r",MENU)
        ui.step("z","Restore files")
        (f.trashed/"extra-file").touch()
        ui.step(YES,"Cannot safely restore")
        assert not f.dir.exists()
        f.expect(["trash"])
    for mode in ("skip","too-big","reloaded"):
        with use(1) as (f,ui):
            ui.step("d","Unload first")
            ui.step(YES,REVIEW)
            ui.step(YES,MOVED)
            ui.step("z","Restore files")
            ui.step(YES,"Reload with the listed")
            if mode=="skip":
                ui.step("\r",MENU)
            else:
                if mode=="too-big":
                    f.flag(mode)
                else:
                    f.ps([dict(f.initial[0],identifier="other")])
                ui.step(YES,"Could not verify all reloads")
            f.intact()
            f.expect(["unload session-0","trash"])
    print("PASS  no fallback on Trash failure / undo collision / replaced contents / reload canceled or blocked")


def changed_files_and_writers():
    with use() as (f,ui):
        ui.step("d",REVIEW)
        f.flag("swap-next")
        ui.step(YES,"The file list changed")
        f.expect([])
        assert f.first.read_bytes()==b"other" and (f.root/"previous").read_bytes()==b"model"
    with use(1) as (f,ui):
        (f.dir/"other.gguf").symlink_to(f.peer_file)
        ui.step("d","Folder protected")
        f.expect([])
        f.intact()
    with use(1,hub=True) as (f,ui):
        f.ps([dict(f.initial[0],quantization={"name":"Q8"})])
        ui.step("d","The target or its settings changed")
        f.expect([])
        f.intact()
    with use() as (f,ui), screen(f.env) as second:
        ui.step("d",REVIEW)
        second.step("d",REVIEW)
        second.step(DELETE,"Skips Trash. No undo.")
        ui.step(YES,MOVED)
        second.step(YES,"Another lmsdeck made changes")
        # The receipt remains usable without a model selected, even if
        # this was the last model in the library.
        (f.root/"models.json").write_text("[]")
        ui.step("\r","z Undo")
        ui.step("z","Restore files")
        ui.step(YES,"Files restored")
        f.expect(["trash"])
        f.intact()
    print("PASS  late same-size replacement / symlink / conflicting quantization / stale writer / undo from empty library")


if __name__=="__main__":
    unload_and_restore()
    choices()
    interrupts()
    undo_guards()
    changed_files_and_writers()
