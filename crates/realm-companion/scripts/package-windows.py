"""Package an already-built Windows companion, verifying its PE architecture and runtime imports."""
import argparse
import hashlib
import json
from pathlib import Path
import struct
import subprocess
import tempfile
import tomllib
import zipfile

parser = argparse.ArgumentParser()
parser.add_argument('--exe', type=Path, required=True)
parser.add_argument('--arch', choices=['x64', 'arm64'], required=True)
parser.add_argument('--out', type=Path, required=True)
parser.add_argument('--swapchain-check', type=Path)
args = parser.parse_args()
root = Path(__file__).resolve().parents[3]
version = tomllib.loads((root/'crates/realm-companion/Cargo.toml').read_text())['package']['version']
data = args.exe.read_bytes()
u16 = lambda at: struct.unpack_from('<H', data, at)[0]
u32 = lambda at: struct.unpack_from('<I', data, at)[0]
assert data[:2] == b'MZ', 'Not a Windows executable'
pe = u32(0x3c)
assert data[pe:pe+4] == b'PE\0\0'
machine = u16(pe+4)
assert machine == {'x64': 0x8664, 'arm64': 0xAA64}[args.arch], 'Wrong executable architecture'
opt = pe+24
assert u16(opt) == 0x20B, 'Expected a PE32+ executable'
stack = struct.unpack_from('<Q', data, opt+72)[0]
assert stack >= 8*1024*1024, 'Companion needs an 8 MB main-thread stack'
sections = []
for i in range(u16(pe+6)):
    at = opt+u16(pe+20)+40*i
    sections.append((u32(at+12), max(u32(at+8), u32(at+16)), u32(at+20)))
def offset(rva):
    for va, size, raw in sections:
        if va <= rva < va+size:
            return raw+rva-va
    raise ValueError('PE RVA outside sections')
imports = []
imports_rva = u32(opt+112+8)
if imports_rva:
    at = offset(imports_rva)
    while any(data[at:at+20]):
        name = offset(u32(at+12))
        imports.append(data[name:data.index(b'\0', name)].decode('ascii'))
        at += 20
assert not any(x.lower().startswith(('vcruntime', 'msvcp140')) for x in imports), 'Dynamic VC runtime unexpectedly required'
commit = subprocess.check_output(['git','rev-parse','HEAD'], cwd=root, text=True).strip()
manifest = dict(version=version, architecture=args.arch, machine=hex(machine), stack_reserve=stack,
                exe_sha256=hashlib.sha256(data).hexdigest(), exe_bytes=len(data), imports=imports,
                source_commit=commit, windows_native_gui_tested=False)
diagnostic = args.swapchain_check.read_bytes() if args.swapchain_check else None
if diagnostic:
    diagnostic_pe = struct.unpack_from('<I', diagnostic, 0x3c)[0]
    assert diagnostic[:2] == b'MZ' and diagnostic[diagnostic_pe:diagnostic_pe+4] == b'PE\0\0'
    assert struct.unpack_from('<H', diagnostic, diagnostic_pe+4)[0] == machine
    manifest['swapchain_check_sha256'] = hashlib.sha256(diagnostic).hexdigest()
name = f'RealmCompanion-{version}-windows-{args.arch}'
args.out.mkdir(parents=True, exist_ok=True)
archive = args.out/(name+'.zip')
readme = f'''Realm Companion {version} — Windows {args.arch}\n\n解压后双击 Start.cmd；首次在设置中填写本机 WoW 1.12 Data 目录与自己的 Realm Agent 状态地址。\n也可将自己的 Data 目录放在程序旁，Start.cmd 会自动使用。此包不含游戏素材、账号或真实角色连接配置。\n设置入口：右键人物或按 F2，也可运行 Settings.cmd。\n配置保存在 %LOCALAPPDATA%\\AzerothFoundry\\companion\\settings.json。\n\n本包是原生 {args.arch} 可执行程序，静态链接 VC 运行库；需要支持 DX12 的显卡驱动。\nWindows 透明窗口默认使用 DX12 DirectComposition；已有 WGPU 环境变量设置会保留。\n\n验证边界：交叉编译及 PE 架构/8MB堆栈/导入检查通过，尚未在 Windows 实机验证图形与交互。\nx64 的隔离 Wine 检查仅验证命令行启动和本地 MPQ/图标读取，不能代表 Windows 桌面验收；ARM64 未运行。\nWindows 表情语音使用系统音频输出；原始动作没有对应语音时保持无声。\nWindows 专用托盘和像素级鼠标穿透尚未适配，不保证与 macOS 版功能一致。\n\n如启动失败，请查看程序目录的 startup.log。界面素材缺失时可运行 CheckData.cmd，独立检查 Data 目录并生成 data-check.log。\n'''
if args.arch == 'x64':
    readme += '\n当前验收目标为 Windows 10/11 x64；尚未完成所有系统/显卡组合的实机验收。\n'
if diagnostic:
    readme += '\n如仍有交换链创建错误，可运行 SwapchainCheck.cmd；独立检测结果保存在 swapchain-check.log。\n'
readme += '\nData目录应直接包含patch.MPQ、terrain.MPQ等文件；不要选到外层父目录或ZIP文件。\n'
start = '''@echo off\nchcp 65001 >nul\nsetlocal\ncd /d "%~dp0"\nif exist "%~dp0Data\\patch.MPQ" (\n  "%~dp0realm-companion.exe" --data "%~dp0Data" %* > "%~dp0startup.log" 2>&1\n) else (\n  "%~dp0realm-companion.exe" %* > "%~dp0startup.log" 2>&1\n)\nif errorlevel 1 (\n  type "%~dp0startup.log"\n  pause\n)\n'''.replace('\n','\r\n')
with tempfile.TemporaryDirectory(dir=args.out) as scratch:
    temp = Path(scratch)/archive.name
    with zipfile.ZipFile(temp, 'w', zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        z.writestr(name+'/realm-companion.exe', data)
        z.writestr(name+'/Start.cmd', start)
        z.writestr(name+'/Settings.cmd', '@echo off\r\ncall "%~dp0Start.cmd" --settings %*\r\n')
        z.writestr(name+'/CheckData.cmd', '@echo off\r\nchcp 65001 >nul\r\nsetlocal\r\ncd /d "%~dp0"\r\nset /p "game_data=WoW Data directory: "\r\nset "game_data=%game_data:"=%"\r\n"%~dp0realm-companion.exe" --check-data "%game_data%" > "%~dp0data-check.log" 2>&1\r\ntype "%~dp0data-check.log"\r\npause\r\n')
        z.writestr(name+'/说明.txt', readme.encode('utf-8-sig'))
        z.writestr(name+'/manifest.json', json.dumps(manifest, indent=2)+'\n')
        if diagnostic:
            z.writestr(name+'/SwapchainCheck.exe', diagnostic)
            z.writestr(name+'/SwapchainCheck.cmd', '@echo off\r\nchcp 65001 >nul\r\ncd /d "%~dp0"\r\n"%~dp0SwapchainCheck.exe" > "%~dp0swapchain-check.log" 2>&1\r\ntype "%~dp0swapchain-check.log"\r\npause\r\n')
        for license in ['LICENSE-APACHE','LICENSE-MIT']:
            z.write(root/license, name+'/'+license)
    with zipfile.ZipFile(temp) as z:
        assert z.testzip() is None
        assert hashlib.sha256(z.read(name+'/realm-companion.exe')).hexdigest() == manifest['exe_sha256']
    temp.replace(archive)
manifest['zip_sha256'] = hashlib.sha256(archive.read_bytes()).hexdigest()
manifest['zip_bytes'] = archive.stat().st_size
(args.out/(name+'.json')).write_text(json.dumps(manifest, indent=2)+'\n')
print(json.dumps({'archive': str(archive), **manifest}, indent=2))
