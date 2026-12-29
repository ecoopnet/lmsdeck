"""Run after cargo build --release. All writable state is temporary."""
import sys, json, os, pty, select, subprocess, tempfile, time
from pathlib import Path

hub='--hub' in sys.argv
binary='target/hub-smoke/release/lmsdeck' if hub else 'target/release/lmsdeck'
with tempfile.TemporaryDirectory() as temp:
    root=Path(temp).resolve()/'.lmstudio'
    (root/'bin').mkdir(parents=True)
    models=[dict(type='llm',modelKey=k,path='vendor/'+k,maxContextLength=8192) for k in ('alpha','beta')]
    (root/'ls').write_text(json.dumps(models))
    ps=root/'ps'
    ps.write_text(json.dumps([dict(models[0],identifier='custom',parallel=1,contextLength=4096,status='idle',queued=0)]))
    cli=root/'bin/lms'
    cli.write_text("""#!/usr/bin/env python3
import json, os, sys
from pathlib import Path
os.chdir(os.path.expanduser('~/.lmstudio'))
op,*args=sys.argv[1:]
if op in ('ls','ps'):
    print(Path(op).read_text())
elif op=='server':
    print('{"running":false}')
elif op=='unload':
    assert args==['custom']
    Path('ps').write_text('[]')
elif op=='load':
    if '--estimate-only' in args:
        size=124.66 if args[args.index('--parallel')+1]=='2' else 120.0
        print('Estimated GPU Memory:',size,'GiB')
        print('Estimated Total Memory:',size,'GiB')
        print('Estimate: This model will fail to load based on your resource guardrails settings.' if Path('warn').exists() else 'Estimate: This model may be loaded based on your resource guardrails settings.')
    else:
        if Path('fail').exists() and args[0]=='beta': sys.exit(1)
        def arg(k):return args[args.index(k)+1]
        m=next(x for x in json.loads(Path('ls').read_text()) if x['modelKey']==args[0])
        m.update(identifier=arg('--identifier') if '--identifier' in args else args[0],parallel=int(arg('--parallel')),contextLength=int(arg('-c')),status='idle',queued=0)
        Path('ps').write_text(json.dumps([m]))
elif op=='get':
    assert args in (['--select','vendor/test'],['--select','https://huggingface.co/vendor/test'])
    print('get OK')
else: sys.exit(2)
""")
    cli.chmod(0o700)
    directory=root/'models/vendor/beta'
    directory.mkdir(parents=True)
    weights=directory/('weights-00001-of-00002.gguf' if hub else 'weights.gguf')
    weights.write_bytes(b'test')
    (root/'.internal').mkdir()
    index=dict(domain='llm',sourceDirectoryType='user',entryPoint=dict(relPath='vendor/beta',absPath=str(weights),rootAbsolutePath=str(root/'models')),containingDirAbsolutePath=str(directory),selfFiles=[dict(absPath=str(weights),sizeBytes=4)])
    (root/'.internal/model-index-cache.json').write_text(json.dumps(dict(models=[index])))
    if hub:
        second=directory/'weights-00002-of-00002.gguf'
        second.write_bytes(b'test')
        index['entryPoint']['absPath']=str(weights)
        index['selfFiles']=[dict(absPath=str(p),sizeBytes=p.stat().st_size) for p in (weights,second)]
        models[1]['path']='vendor/beta/'+weights.name
        (root/'ls').write_text(json.dumps(models))
        index['entryPoint']['relPath']=models[1]['path']
        (root/'.internal/model-index-cache.json').write_text(json.dumps(dict(models=[index])))
    master,slave=pty.openpty()
    import termios, fcntl, struct, re
    fcntl.ioctl(slave,termios.TIOCSWINSZ,struct.pack("HHHH",28,120,0,0))
    proc=subprocess.Popen([binary,'--lang','ja'],env=dict({k:v for k,v in os.environ.items() if not k.startswith("LMSDECK_")},HOME=temp,TERM="xterm-256color"),stdin=slave,stdout=slave,stderr=slave)
    def step(expect,keys):
        data=b''
        end=time.monotonic()+20
        # Ratatui can position the cursor across blank cells instead of sending spaces.
        while expect.replace(' ', '').encode() not in re.sub(rb'\x1b\[[0-9;?]*[a-zA-Z]', b'', data).replace(b' ', b''):
            assert time.monotonic()<end, data.decode(errors='replace')
            if select.select([master],[],[],0.2)[0]:data+=os.read(master,8192)
        os.write(master,keys.encode())
    def menu(keys):step('q 終了',keys)
    def config():
        step('次へ','4096\r')
        step('見積もりへ','2\r')
        step('v 原文','y')
    try:
        menu('D')
        step('総容量','\r')
        menu('U')
        step('直接照合','n')
        if hub:
            mode=root/'mode'
            mode.write_text('same')
            menu('n')
            step('vendor/test','1\r')
            step('ダウンロード処理終了','\r')
            menu('j')
            step('beta','U')
            step('推定配布元','\r')
            step('現行版と一致','\r')
            dest=directory.parent/('beta-rev-'+'b'*12)/weights.name
            for check in ['corrupt','valid']:
                mode.write_text(check)
                menu('U')
                step('推定配布元','\r')
                step('内容が異なります','y')
                step('照合失敗' if check=='corrupt' else '配布版を追加しました','\r')
                assert weights.read_bytes()==b'test'
                if check=='corrupt':assert not dest.parent.exists()
                else:assert dest.read_bytes()==dest.with_name(second.name).read_bytes()==b'GGUF'
            # The hub test build moves the fixture to a temporary folder.
            menu('d')
            step('キャンセル','\t')
            step('› ゴミ箱へ移動','\r')
            step('ゴミ箱への移動を確認しました','\r')
            assert not directory.exists()
            for shard in (weights,second):
                assert (root/'test-trash'/shard.name).read_bytes()==b'test'
            assert dest.read_bytes()==b'GGUF'
            menu('q')
            assert proc.wait(timeout=5)==0
            print('PASS  activity / busy guard / invalid confirmation / changed target / force / feed / exact hash / rejected bad hash / separate revision / confirmed move of both test shards')
            sys.exit()
        menu('w')
        step('API サーバー停止中','\r')
        menu('')
        original=ps.read_text()
        busy=json.loads(original)[0]
        busy.update(status='generating',queued=2)
        ps.write_text(json.dumps([busy]))
        os.write(master,b'u')
        step('待ち2件','\r')
        menu('F')
        step('強制解放するには force と入力','no\r')
        menu('F')
        step('強制解放するには force と入力','')
        assert json.loads(ps.read_text())==[busy]
        ps.write_text(json.dumps([dict(busy,parallel=3)]))
        os.write(master,b'force\r')
        step('対象または設定が変わりました','\r')
        menu('F')
        step('強制解放するには force と入力','force\r')
        step('解放済み','\r')
        assert json.loads(ps.read_text())==[]
        menu('')
        ps.write_text(original)
        os.write(master,b'r')
        (root/'warn').touch()
        menu('p')
        step('次へ','4096\r')
        step('見積もりへ','2\r')
        step('+4.66 GiB','v')
        step('will fail to load','v')
        step('警告','e')
        step('次へ','\r')
        step('見積もりへ','2\r')
        step('警告','y')
        step('保護設定を維持','n')
        step('警告','q')
        assert json.loads(ps.read_text())[0]['parallel']==1
        (root/'warn').unlink()
        menu('d')
        step('先にアンロード','\r')
        menu('p')
        config()
        step('ロード確認済み','\r')
        assert json.loads(ps.read_text())[0]['parallel']==2
        menu('\x1b[B')
        step('beta', 's')
        (root/'fail').touch()
        config()
        step('Enter で一覧へ','\r')
        assert json.loads(ps.read_text())[0]['identifier']=='custom'
        menu('d')
        step('キャンセル','\r')
        menu('d')
        step('キャンセル','\t')
        step('› ゴミ箱へ移動','\x1b')
        menu('d')
        step('キャンセル','\x1b[C')
        step('› ゴミ箱へ移動','')
        prior_status=ps.read_text()
        ps.write_text(json.dumps([dict(models[1],identifier='late',contextLength=4096)]))
        os.write(master,b'\r')
        step(json.loads(Path("locales/ja.json").read_text())["loaded_block"],'')
        ps.write_text(prior_status)
        os.write(master,b'\r')
        assert weights.exists()
        (directory/'extra').touch()
        menu('d')
        step('保護しました','\r')
        (root/'fail').unlink()
        menu('s')
        config()
        step('ロード確認済み','\r')
        assert json.loads(ps.read_text())[0]['modelKey']=='beta'
        menu('i')
        step('Hugging','vendor/test\r')
        step('ダウンロード処理終了','\r')
        menu('q')
        assert proc.wait(timeout=5)==0
        print('PASS  activity / busy guard / invalid confirmation / changed target / force / disk / update cancel / loaded protection / arrow / parallel / rollback / switch / install')
    finally:
        if proc.poll() is None:proc.kill()
