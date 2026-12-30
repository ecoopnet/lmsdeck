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
    import time
    from urllib.parse import parse_qs, urlparse
    assert 'LMSDECK_API_TOKEN' not in os.environ
    root=Path(os.environ['HOME'],'.lmstudio')
    query=parse_qs(urlparse(url).query)
    with (root/'queries').open('a') as f:
        f.write(json.dumps(sys.argv[1:])+'\\n')
    assert query['limit']==['100'] and query['gated']==['false']
    if mode=='slow':
        (root/'pending').write_text(str(os.getpid()))
        time.sleep(45)
        raise AssertionError("slow request was not canceled")
    if mode=='broken':
        print('{')
        sys.exit(0)
    if '--data-urlencode' in sys.argv:
        term=sys.argv[sys.argv.index('--data-urlencode')+1]
        assert term=='search=日本語&a=b+%#[]'
        data=[{'id':'vendor/search-result'}]
    elif query.get('author')==['lmstudio-community']:
        assert query['filter']==['gguf']
        if query['sort']==['downloads']:
            data=[{'id':'lmstudio-community/popular-choice','downloads':1500}]
        else:
            data=[{'id':'lmstudio-community/Latest-Model-'+'abc-'*35+'GGUF','createdAt':'2026-01-02'},
                  {'id':'lmstudio-community/Another-model','tags':['license:apache-2.0']},
                  {'id':'vendor/wrong-author'}]
    elif query.get('author')==['mlx-community']:
        assert query['filter']==['mlx']
        data=[{'id':'mlx-community/Example-MLX-4bit'}]
    else:
        assert 'author' not in query and query['filter']==['gguf']
        data=[{'id':'vendor/beta'},{'id':'vendor/test','createdAt':'2026-01-02'}]
    print(json.dumps(data))
elif url.endswith('/api/models/vendor/beta?blobs=true'):
    data=b'test' if mode=='same' else b'GGUF'
    print(json.dumps(dict(sha=commit,siblings=[dict(rfilename=f'weights-{i:05}-of-00002.gguf',lfs=dict(sha256=hashlib.sha256(data).hexdigest(),size=4)) for i in [1,2]])))
else:
    assert '/vendor/beta/resolve/'+commit+'/weights-' in url
    assert '--silent' in sys.argv and '--progress-bar' not in sys.argv
    if mode=='cancel':
        import time
        sys.stdout.buffer.write(b'GG')
        sys.stdout.buffer.flush()
        Path(os.environ['HOME'],'.lmstudio','transfer-pid').write_text(str(os.getpid()))
        time.sleep(15)
        sys.exit(1)
    sys.stdout.buffer.write(b'fake' if mode=='corrupt' and '00002-of-' in url else b'GGUF')
""")
    mock.chmod(0o700)
    path=test/'src/hub.rs'
    src=path.read_text()
    assert src.count('"/usr/bin/curl"')==1
    path.write_text(src.replace('"/usr/bin/curl"', 'r#"'+str(mock)+'"#'))
    trash=test/'mock-trash'
    trash.write_text(r"""#!/usr/bin/env python3
import os,sys
from pathlib import Path
root = Path(os.environ['HOME']).resolve()/'.lmstudio'
args = sys.argv[1:]
if sys.platform != 'darwin':
    assert args.pop(0) == 'trash'
if (root/'removal-fixture').is_file():
    assert args == [str(root/'models/vendor/alpha-GGUF')]
    if (root/'fail-trash').exists():
        sys.exit(1)
    # Simulate Trash assigning a different name because of a collision.
    dest = root.parent / ('.Trash' if sys.platform=='darwin' else '.local/share/Trash/files')
    dest.mkdir(parents=True,exist_ok=True)
    folder = dest / 'alpha-2'
    if sys.platform == 'linux':
        import urllib.parse
        info = dest.parent/'info'
        info.mkdir(exist_ok=True)
        (info/'alpha-2.trashinfo').write_text('[Trash Info]\nPath='+urllib.parse.quote(args[0])+'\n')
    Path(args[0]).rename(folder)
    with (root/'log').open('a') as log:
        print('trash',file=log)
    sys.exit(0)
assert args == [str(root/'models/vendor/beta')]
assert (root/'mode').read_text() == 'valid'
Path(args[0]).rename(root/'test-trash')
""")
    trash.chmod(0o700)
    path=test/'src/removal/files.rs'
    src=path.read_text()
    for native in ('"/usr/bin/trash"', '"/usr/bin/gio"'):
        assert src.count(native)==1
        src=src.replace(native, 'r#"'+str(trash)+'"#')
    path.write_text(src)
    env=dict(os.environ,CARGO_TARGET_DIR=str(Path('target/hub-smoke').resolve()))
    subprocess.run(['cargo','build','--offline','--release','--locked'],cwd=test,check=True,env=env)
    subprocess.run(['python3','smoke.py','--hub'],check=True)
    binary=Path('target/hub-smoke/release/lmsdeck').resolve()
    subprocess.run(['python3','removal_smoke.py'],check=True,env=dict(os.environ,LMSDECK_TEST_BIN=str(binary)))
