"""Replace curl and the OS Trash commands only in a throwaway build."""
import os, shutil, subprocess, tempfile
from pathlib import Path

with tempfile.TemporaryDirectory() as tmp:
    test=Path(tmp).resolve()
    for name in ['Cargo.toml','Cargo.lock','build.rs']:
        shutil.copy(name,test)
    shutil.copytree('locales',test/'locales')
    shutil.copytree('src',test/'src')
    mock=test/'curl'
    mock.write_text("""#!/usr/bin/env python3
import hashlib,json,sys,os
from pathlib import Path
url=sys.argv[-1]
assert url.startswith('https://huggingface.co/')
mode=Path(os.environ['HOME'],'.lmstudio','mode').read_text()
commit='b'*40
if '/api/models?' in url:
    print(json.dumps([{'id':'vendor/test','createdAt':'2026-01-02'}]))
elif url.endswith('/api/models/vendor/beta?blobs=true'):
    data=b'test' if mode=='same' else b'GGUF'
    print(json.dumps(dict(sha=commit,siblings=[dict(rfilename=f'weights-{i:05}-of-00002.gguf',lfs=dict(sha256=hashlib.sha256(data).hexdigest(),size=4)) for i in [1,2]])))
else:
    assert '/vendor/beta/resolve/'+commit+'/weights-' in url
    sys.stdout.buffer.write(b'fake' if mode=='corrupt' and '00002-of-' in url else b'GGUF')
""")
    mock.chmod(0o700)
    path=test/'src/hub.rs'
    src=path.read_text()
    assert src.count('"/usr/bin/curl"')==1
    path.write_text(src.replace('"/usr/bin/curl"', 'r#"'+str(mock)+'"#'))
    trash=test/'mock-trash'
    trash.write_text("""#!/usr/bin/env python3
import os,sys
from pathlib import Path
root = Path(os.environ['HOME']).resolve()/'.lmstudio'
args = sys.argv[1:]
if sys.platform != 'darwin':
    assert args.pop(0) == 'trash'
assert args == [str(root/'models/vendor/beta')]
assert (root/'mode').read_text() == 'valid'
Path(args[0]).rename(root/'test-trash')
""")
    trash.chmod(0o700)
    path=test/'src/main.rs'
    src=path.read_text()
    for native in ('"/usr/bin/trash"', '"/usr/bin/gio"'):
        assert src.count(native)==1
        src=src.replace(native, 'r#"'+str(trash)+'"#')
    path.write_text(src)
    env=dict(os.environ,CARGO_TARGET_DIR=str(Path('target/hub-smoke').resolve()))
    subprocess.run(['cargo','build','--offline','--release','--locked'],cwd=test,check=True,env=env)
    subprocess.run(['python3','smoke.py','--hub'],check=True)
