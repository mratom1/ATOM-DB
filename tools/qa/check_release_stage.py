#!/usr/bin/env python3
"""Fail closed if the explicit consolidated release-mode push is not a staging commit."""
import json, subprocess
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
MARKER='release/source-staging-0.4.2.json'
def check():
    subject=subprocess.check_output(['git','show','-s','--format=%s','HEAD'],cwd=ROOT,text=True).strip()
    if not subject.startswith('ATOM DB 0.4.2 exact full-release staging:'):raise ValueError('not an explicit release staging commit')
    changed=subprocess.check_output(['git','diff','--name-only','HEAD^','HEAD'],cwd=ROOT,text=True).splitlines()
    if MARKER not in changed:raise ValueError('release staging marker must actually change in this commit')
    if json.loads((ROOT/MARKER).read_text())!={'version':'0.4.2','purpose':'exact main-source validation and packaging only; not publication approval','publish':False,'consolidated_apple':True}:raise ValueError('invalid consolidated release marker')
    print('Explicit release staging marker verified; no publication approval')
if __name__=='__main__':check()
