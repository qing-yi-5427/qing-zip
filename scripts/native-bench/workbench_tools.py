"""Native tools against ordinary disposable inputs. No Explorer, clipboard or network use."""
import hashlib
import json
import re
import time

import win32con as wc

from host import digest
from workbench import Access, launch, main, require, same_tree, until


def field(w, name, value, clear=0):
    w.button(name, Access.EDIT)
    # The focused field installs its text handler during the next GPUI paint.
    # A private desktop may render slower than the visible interactive one.
    until(lambda: w.wait_for(name, Access.EDIT).focus, f"No focus for {name}")
    if clear:
        w.input.key(wc.VK_END)
        for _ in range(clear):
            w.input.key(wc.VK_BACK)
    w.input.text(str(value))
    time.sleep(.11)


def has(w, prefix):
    return any(x.name.startswith(prefix) for x in w.ax.snapshot())


def sha(data):
    return hashlib.sha256(data).hexdigest()


def split(w, path):
    w.button("分割文件")
    field(w,"来源文件",path)
    field(w,"每块大小",1,3)
    w.button("单位 MiB")
    w.wait_for("KiB", Access.MENU)
    units = {x.name for x in w.ax.snapshot() if x.role==Access.MENU}
    require(units=={"字节","KiB","MiB","GiB"}, f"Unexpected units {units}")
    w.button("KiB",Access.MENU)
    w.shot("01-split")
    w.button("开始")
    w.wait_for("分块数  3")
    w.wait_for(f"原始字节  {path.stat().st_size}")
    w.wait_for(f"SHA-256  {digest(path)}")
    w.shot("02-split-result")
    w.key(wc.VK_ESCAPE)
    parts=path.with_name(path.name+".parts")
    entries=json.loads((parts/"qing-zip-parts.json").read_text(encoding="utf-8"))
    require(entries["version"]==1 and entries["name"]==path.name
            and entries["size"]==path.stat().st_size and entries["sha256"]==digest(path),
            "Manifest totals differ")
    all_parts={}
    for i,row in enumerate(entries["parts"]):
        name=f"{path.name}.{i+1:03}"
        raw=(parts/name).read_bytes()
        require(row=={"size":len(raw),"sha256":sha(raw),"name":name}, "Wrong manifest part")
        all_parts[name]=raw
    require([len(x) for x in all_parts.values()]==[1024,1024,path.stat().st_size-2048],
            "Incorrect chunk sizes")
    require(b"".join(all_parts.values())==path.read_bytes(), "Incorrect split content")
    return parts,all_parts


def join(w,first,size=None):
    w.button("合并文件")
    field(w,"首卷 .001",first)
    if size is not None:
        field(w,"原始总字节数",size)
    w.button("开始")


def roundtrip(exe,root,out,result):
    sample = root/"data.bin"
    raw = bytes(range(251))*11
    sample.write_bytes(raw)
    with launch(exe,[],root/"profile",out,result) as w:
        w.button("工具箱")
        folder,parts=split(w,sample)
        original=dict(parts)
        original["qing-zip-parts.json"]=(folder/"qing-zip-parts.json").read_bytes()
        first=folder/"data.bin.001"
        join(w,first,len(raw))
        w.wait_for("已按清单校验各分块和合并文件。")
        w.wait_for(f"合并字节  {len(raw)}")
        w.wait_for("分块数  3")
        w.wait_for(f"SHA-256  {sha(raw)}")
        w.shot("03-verified")
        same_tree(folder,dict(original,**{sample.name:raw}))
        w.key(wc.VK_ESCAPE)
        join(w,first)
        until(lambda:has(w,"状态  失败"),"Existing target accepted")
        w.shot("04-existing")
        w.key(wc.VK_ESCAPE)
        same_tree(folder,dict(original,**{sample.name:raw}))
        manual=root/"manual"
        manual.mkdir()
        for name,chunk in parts.items():
            (manual/name).write_bytes(chunk)
        join(w,manual/first.name,len(raw))
        w.wait_for("未提供清单，不能证明最后一卷完整。")
        w.wait_for(f"SHA-256  {sha(raw)}")
        w.shot("05-no-manifest")
        same_tree(manual,dict(parts,**{sample.name:raw}))
    require(sample.read_bytes()==raw,"Original was modified")
    result.update(output_sha256=sha(raw),verified_parts=3,source_preserved=True,
                  refused_overwrite=True,unverified_warning=True)


def refusal(exe,root,out,result):
    sample = root/"data.bin"
    raw = bytes(range(251))*11
    sample.write_bytes(raw)
    with launch(exe,[],root/"profile",out,result) as w:
        w.button("工具箱")
        folder,parts=split(w,sample)
        manifest=(folder/"qing-zip-parts.json").read_bytes()
        original=dict(parts)
        original["qing-zip-parts.json"]=manifest
        cases=["missing","corrupt","total","later","last","manifest"]
        for index,reason in enumerate(cases):
            patch=dict(original)
            if reason=="missing":
                del patch["data.bin.002"]
            elif reason=="corrupt":
                patch["data.bin.002"]=b"-"*1024
            elif reason=="last":
                del patch["data.bin.003"]
            elif reason=="manifest":
                data=json.loads(manifest)
                data["sha256"]="0"*64
                patch["qing-zip-parts.json"]=json.dumps(data).encode()
            elif reason=="total":
                del patch["qing-zip-parts.json"]
            scratch=root/reason
            scratch.mkdir()
            for name,chunk in patch.items():
                (scratch/name).write_bytes(chunk)
            first="data.bin.002" if reason=="later" else "data.bin.001"
            join(w,scratch/first,len(raw)+1 if reason=="total" else None)
            until(lambda:has(w,"状态  失败"),f"{reason} was accepted")
            w.shot(f"{index+3:02}-{reason}")
            w.key(wc.VK_ESCAPE)
            same_tree(scratch,patch)
    same_tree(folder,original)
    require(sample.read_bytes()==raw,"Original was modified")
    result.update(refused=cases,source_preserved=True,no_partial_publish=True)


def open_system_tool(w, name):
    # This category is below the fold on the 1024x720 hosted work area.
    # Scroll the real tool list, retaining the normal hit-target checks.
    w.wait_for("搜索工具", Access.EDIT)
    w.wheel(8)
    w.button(name, Access.BUTTON)


def benchmark(w,iterations=1):
    open_system_tool(w, "性能测试")
    field(w,"线程数",1,3)
    field(w,"轮数",iterations,2)
    w.button("字典大小 16 MiB")
    until(lambda: any(x.role == Access.MENU for x in w.ax.snapshot()),
          "Dictionary menu was not displayed")
    opts=[x.name for x in w.ax.snapshot() if x.role==Access.MENU]
    expected = ["256 KiB", "512 KiB", *[f"{1<<i} MiB" for i in range(9)]]
    require(opts == expected, f"Incorrect dictionary units or order: {opts}")
    w.key(wc.VK_HOME)
    w.submit()
    w.shot("01-parameters")
    w.button("开始测试")
    w.wait_for("取消任务")
    w.wait_for("转到后台")
    w.shot("02-running")


def benchmark_cancel(exe,root,out,result):
    with launch(exe,[],root/"profile",out,result) as w:
        w.button("工具箱")
        open_system_tool(w, "性能测试")
        field(w,"线程数",257,3)
        w.button("开始测试")
        w.wait_for("请为线程数输入 1 到 256 之间的整数。")
        field(w,"线程数",1,3)
        field(w,"轮数",21,2)
        w.button("开始测试")
        w.wait_for("请为轮数输入 1 到 20 之间的整数。")
        w.shot("00-checks")
        w.key(wc.VK_ESCAPE)
        benchmark(w,20)
        w.button("取消任务")
        until(lambda:has(w,"状态  已取消"), "No cancellation receipt", 15)
        w.absent("取消任务")
        require(not any("null" in x.name or "MIPS" in x.name for x in w.ax.snapshot()),
                "Cancelled tool showed a score")
        w.shot("03-cancelled")
    result.update(thread_limit=True,iteration_limit=True,cancelled=True)


def benchmark_finish(exe,root,out,result):
    with launch(exe,[],root/"profile",out,result) as w:
        w.button("工具箱")
        benchmark(w,1)
        w.button("转到后台")
        w.wheel(-8)
        w.button("分割文件")
        draft=root/"retain-this-path"
        field(w,"来源文件",draft)
        w.shot("03-draft")
        # Poll the job object, without changing foreground Windows desktop,
        # until only the qing-zip host remains. Re-read the actual receipt too.
        until(lambda:len(w.app.pids())<=1, "Engine process did not finish", 80)
        time.sleep(.45)
        w.wait_for("每块大小",Access.EDIT)
        w.shot("04-unchanged")
        w.key(wc.VK_ESCAPE)
        w.button("任务")
        until(lambda:has(w,"引擎基准测试  ·  已完成"),"No completed benchmark in history",15)
        w.button("详情")
        w.wait_for("引擎报告")
        w.wait_for("参数  1 线程    256 KiB 字典    1 轮")
        until(lambda: any(re.fullmatch(r"耗时  \d+\.\d\d 秒", x.name) for x in w.ax.snapshot()),
              "Missing recorded elapsed time")
        values=[x.name for x in w.ax.snapshot() if x.name.startswith(("压缩  ","解压  "))]
        require(len(values)==2 and all(re.search(r"[1-9]\d* KiB/s +CPU \d+% +\d+ MIPS",v)
                                           for v in values),f"Missing scores {values}")
        w.button("引擎报告")
        until(lambda: any("Avr:" in x.name for x in w.ax.snapshot()), "No raw report")
        w.shot("05-finished")
    require(not draft.exists(),"Draft had a file side effect")
    result.update(finished=True,background_draft=True,metrics=values)


def help_and_formats(exe,root,out,result):
    with launch(exe,[],root/"profile",out,result) as w:
        w.button("工具箱")
        open_system_tool(w, "格式支持")
        w.wait_for("格式与能力")
        until(lambda:has(w,"可读取  ") and has(w,"可创建  "),"No engine capabilities")
        capabilities=[x.name for x in w.ax.snapshot() if x.name.startswith(("可读取  ","可创建  "))]
        require(all("zip" in x and "7z" in x for x in capabilities),"Incomplete capabilities")
        require(has(w,"当前引擎  NanaZip"),"Unexpected bundled backend")
        w.shot("01-formats")
        w.button("查看引擎路径与技术说明")
        until(lambda:has(w,"引擎路径  "),"Missing runtime origin")
        w.wheel(6)
        w.shot("01-technical")
        w.key(wc.VK_ESCAPE)
        w.button("主菜单")
        w.button("使用说明",Access.MENU)
        w.wait_for("键盘操作")
        w.wait_for("Ctrl + O  打开压缩包")
        w.shot("02-help")
        w.key(wc.VK_ESCAPE)
        w.button("主菜单")
        w.button("关于 qing-zip",Access.MENU)
        w.wait_for("项目代码  MIT License")
        w.wait_for("项目主页")
        w.wait_for("版本记录")
        versions=[x.name for x in w.ax.snapshot() if x.name.startswith("版本  ") and "Windows x64" in x.name]
        require(len(versions)==1,"Missing executable identity")
        w.shot("03-about")
    result.update(version=versions[0],formats=capabilities,external_actions=False)


if __name__ == "__main__":
    raise SystemExit(main({f.__name__:f for f in
                           (roundtrip,refusal,benchmark_cancel,benchmark_finish,help_and_formats)}))
