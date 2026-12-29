"""Assemble four native binaries locally. No registry or publication calls."""
import argparse, hashlib, io, json, re, shutil, struct, subprocess, tarfile
from pathlib import Path
import notices
import readme

root=Path(__file__).resolve().parent.parent
targets={
    'darwin-arm64':'aarch64-apple-darwin',
    'darwin-x64':'x86_64-apple-darwin',
    'linux-arm64':'aarch64-unknown-linux-musl',
    'linux-x64':'x86_64-unknown-linux-musl',
}
version=re.search(r'^version = "([0-9]+\.[0-9]+\.[0-9]+)"',(root/'Cargo.toml').read_text(),re.M)[1]

debian_version = version + "-1"

def archive(files, directories=()):
    buf=io.BytesIO()
    with tarfile.open(fileobj=buf,mode='w:gz',format=tarfile.GNU_FORMAT) as tar:
        # dpkg needs directory entries before installing files into a new path.
        for directory in directories:
            entry = tarfile.TarInfo(directory)
            entry.type = tarfile.DIRTYPE
            entry.mode = 0o755
            tar.addfile(entry)
        for name,(data,mode) in files.items():
            entry=tarfile.TarInfo(name)
            entry.mode=mode
            entry.size=len(data)
            tar.addfile(entry,io.BytesIO(data))
    return buf.getvalue()

def deb(binary,arch,owner,copyright_text):
    control=f"""Package: lmsdeck
Version: {debian_version}
Architecture: {arch}
Section: utils
Priority: optional
Maintainer: {owner} <{owner}@users.noreply.github.com>
Depends: coreutils
Recommends: curl, openssl, ca-certificates, libglib2.0-bin, lsof, openssh-client
Description: Interactive LM Studio model manager
 Install LM Studio or llmster separately on the host managing the models.
"""
    data = archive({
        './usr/bin/lmsdeck': (binary, 0o755),
        './usr/share/doc/lmsdeck/copyright': (copyright_text, 0o644),
    }, directories=('./', './usr/', './usr/bin/', './usr/share/',
                    './usr/share/doc/', './usr/share/doc/lmsdeck/'))
    out=bytearray(b'!<arch>\n')
    for name,body in [('debian-binary',b'2.0\n'),('control.tar.gz',archive({'./control':(control.encode(),0o644)})),('data.tar.gz',data)]:
        out.extend(f'{name:<16}{0:<12}{0:<6}{0:<6}{"100644":<8}{len(body):<10}`\n'.encode())
        out.extend(body)
        if len(body)%2: out.extend(b'\n')
    return out

def check(platform,blob):
    arm=platform.endswith('arm64')
    if platform.startswith('darwin'):
        ok=blob[:4]==b'\xcf\xfa\xed\xfe' and struct.unpack_from('<I',blob,4)[0]==(0x100000c if arm else 0x1000007)
    else:
        ok=blob[:6]==b'\x7fELF\x02\x01' and struct.unpack_from('<H',blob,18)[0]==(183 if arm else 62)
    if not ok or b'/Users/' in blob or b'/home/runner/' in blob or b'/build/Documents/' in blob:
        raise ValueError(f'{platform}: unexpected target or embedded local build path')

def assemble(owner):
    if not re.fullmatch('[a-zA-Z0-9][a-zA-Z0-9-]{0,38}',owner): raise ValueError('Invalid repository owner')
    out=root/'dist'/'release'
    out.mkdir(parents=True,exist_ok=True)
    repo=f'https://github.com/{owner}/lmsdeck'
    package=out/'npm'
    package.mkdir(exist_ok=True)
    docs={'LICENSE':((root/'LICENSE').read_bytes(),0o644)}
    for name in ('README.md','README.ja.md'):
        docs[name]=(readme.packaged(root,name,owner+'/lmsdeck',version),0o644)
    licenses = notices.collect(targets.values())
    docs[notices.FILENAME] = (licenses, 0o644)
    for name,(data,_) in docs.items(): (package/name).write_bytes(data)
    files=[]
    for platform,target in targets.items():
        native=root/'target'/target/'release/lmsdeck'
        binary=native.read_bytes()
        check(platform,binary)
        path=package/'bin'/platform/'lmsdeck'
        path.parent.mkdir(parents=True,exist_ok=True)
        path.write_bytes(binary)
        path.chmod(0o755)
        files.append(out/f'lmsdeck-{version}-{platform}.tar.gz')
        files[-1].write_bytes(archive({**docs,'lmsdeck':(binary,0o755)}))
        if platform.startswith('linux'):
            arch='arm64' if platform.endswith('arm64') else 'amd64'
            files.append(out/f'lmsdeck_{debian_version}_{arch}.deb')
            files[-1].write_bytes(deb(binary,arch,owner,docs['LICENSE'][0]+b'\n'+licenses))
    shutil.copyfile(root/'packaging/launcher',package/'lmsdeck')
    (package/'lmsdeck').chmod(0o755)
    manifest=dict(name='lmsdeck',version=version,description='Terminal model manager for LM Studio, locally or over SSH and HTTP',license='MIT',repository='github:'+owner+'/lmsdeck',os=['darwin','linux'],cpu=['arm64','x64'],bin={'lmsdeck':'lmsdeck'},files=['bin','lmsdeck','README.ja.md',notices.FILENAME])
    (package/'package.json').write_text(json.dumps(manifest,indent=2)+'\n')
    subprocess.run(['npm','pack','--silent','--ignore-scripts','--pack-destination',str(out)],cwd=package,check=True)
    files.append(out/f'lmsdeck-{version}.tgz')
    with tarfile.open(files[-1]) as tar:
        if tar.extractfile('package/'+notices.FILENAME).read() != licenses:
            raise ValueError("Incomplete dependency notices in npm archive")
        for name in ('README.md','README.ja.md'):
            if tar.extractfile('package/'+name).read() != docs[name][0]:
                raise ValueError(f'Incorrect media links in {name}')
        for filename in ['lmsdeck']+['bin/'+k+'/lmsdeck' for k in targets]:
            if not tar.getmember('package/'+filename).mode&0o111:raise ValueError(filename)
    formula=out/'lmsdeck.rb'
    with formula.open('w') as f:
        subprocess.run(['ruby','packaging/formula.rb',owner],cwd=root,stdout=f,check=True)
    subprocess.run(['ruby','-c',str(formula)],check=True)
    files.append(formula)
    (out/'SHA256SUMS').write_text(''.join(f'{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.name}\n' for p in files))
    print(out)

if __name__=='__main__':
    parser=argparse.ArgumentParser()
    parser.add_argument('owner')
    assemble(parser.parse_args().owner)
