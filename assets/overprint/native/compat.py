"""Lossless private-copy adaptation of fork PCB formats for stock pcbnew."""
from pathlib import Path
import json
import os
import re
import subprocess
import shutil


def readable_source(source):
    source=Path(source)
    with source.open('r',encoding='utf-8') as handle:
        header=handle.read(512)
    version=re.search(r'\(version\s+(\d+)\)',header)
    if not version or int(version.group(1))<=20260206:
        return source
    executable=os.environ.get('SILK_KICAD_CLI')
    if not executable:
        raise ValueError('KiCad fork compatibility export requires the selected Backplane runtime.')
    input_dir=source.parent/'compat-input';input_dir.mkdir(exist_ok=True)
    copied=input_dir/source.name;shutil.copyfile(source,copied)
    project=copied.with_suffix('.kicad_pro')
    project.write_text(json.dumps({'meta':{'filename':project.name,'version':1}}))
    output=source.parent/'compatible'
    environment=dict(os.environ)
    for key,name in [('KICAD_CONFIG_HOME','compat-config'),('KICAD_CACHE_HOME','compat-cache'),('KICAD_DOCUMENTS_HOME','compat-documents')]:
        folder=source.parent/name;folder.mkdir(exist_ok=True);environment[key]=str(folder)
    environment['KICAD_INHIBIT_SETTINGS_WRITES']='1'
    command=[executable,'project','downgrade','--target','10.0','--report-json',str(source.parent/'compatibility.json'),'-o',str(output),str(project)]
    # No --force or --drop-approximations: unsupported features must stop export.
    result=subprocess.run(command,env=environment,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,timeout=15)
    converted=output/source.name
    if result.returncode or not converted.is_file() or converted.stat().st_size>50*1024*1024:
        raise ValueError('KiCad could not make a lossless compatibility snapshot.')
    return converted
