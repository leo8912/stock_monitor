# -*- coding: utf-8 -*-
"""抓取真实原始响应并落盘（UTF-8），供 Rust / Python 双解析器做确定性对拍。

用法：
  python scripts/capture_raw.py            # 抓默认标的
  python scripts/capture_raw.py --codes 600000,000559

产出：
  out/raw_sina.txt  新浪 A 股原始响应（已由 GB18030 解码为 UTF-8 文本）
  out/raw_hk.txt    港股原始响应（UTF-8 通道，原样）
  out/raw_meta.json 记录本次抓取的标的清单
"""

import argparse
import json
import os
import time

import requests

SINA_URL = "http://hq.sinajs.cn/rn={ts}&list={codes}"
HK_URL = "http://sqt.gtimg.cn/utf8/q={codes}"
TENCENT_URL = "http://qt.gtimg.cn/q={codes}"
SINA_HEADERS = {"Referer": "http://finance.sina.com.cn/"}
UA = (
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 "
    "(KHTML, like Gecko) Chrome/54.0.2840.100 Safari/537.36"
)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--a-codes", default="600000,000559,600879,sh000001")
    parser.add_argument("--hk-codes", default="01810,00700")
    parser.add_argument("--out", default="out")
    args = parser.parse_args()

    os.makedirs(args.out, exist_ok=True)
    ts = int(time.time() * 1000)

    a_codes = [c.strip() for c in args.a_codes.split(",") if c.strip()]
    prefixed = []
    for code in a_codes:
        if code[:2] in ("sh", "sz", "bj"):
            prefixed.append(code)
        elif code[0] in "5679":
            prefixed.append("sh" + code[-6:])
        else:
            prefixed.append("sz" + code[-6:])
    resp = requests.get(
        SINA_URL.format(ts=ts, codes=",".join(prefixed)),
        headers={**SINA_HEADERS, "User-Agent": UA},
        timeout=15,
    )
    sina_text = resp.content.decode("gb18030")
    with open(os.path.join(args.out, "raw_sina.txt"), "w", encoding="utf-8") as f:
        f.write(sina_text)

    hk_codes = [c.strip() for c in args.hk_codes.split(",") if c.strip()]
    resp2 = requests.get(
        HK_URL.format(codes=",".join("r_hk" + c for c in hk_codes)),
        headers={"User-Agent": UA},
        timeout=15,
    )
    hk_text = resp2.content.decode("utf-8")
    with open(os.path.join(args.out, "raw_hk.txt"), "w", encoding="utf-8") as f:
        f.write(hk_text)

    resp3 = requests.get(
        TENCENT_URL.format(codes=",".join(prefixed)),
        headers={"User-Agent": UA},
        timeout=15,
    )
    tencent_text = resp3.content.decode("gb18030")
    with open(os.path.join(args.out, "raw_tencent.txt"), "w", encoding="utf-8") as f:
        f.write(tencent_text)

    with open(os.path.join(args.out, "raw_meta.json"), "w", encoding="utf-8") as f:
        json.dump({"a_codes": a_codes, "hk_codes": hk_codes, "ts": ts}, f, ensure_ascii=False)

    print(f"新浪 {len(sina_text)} 字符 → out/raw_sina.txt")
    print(f"港股 {len(hk_text)} 字符 → out/raw_hk.txt")
    print(f"腾讯 {len(tencent_text)} 字符 → out/raw_tencent.txt")
    print("新浪首行:", sina_text.splitlines()[0][:80])


if __name__ == "__main__":
    main()
