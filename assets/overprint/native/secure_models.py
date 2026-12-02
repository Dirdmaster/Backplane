"""Resolve only project-local or installed KiCad-library models into private copies."""
from pathlib import Path
import tempfile
import os
import models

MAX_FILE = 32 * 1024 * 1024
MAX_TOTAL = 64 * 1024 * 1024
MAX_FILES = 256


def inside(path, roots):
    return any(path == root or root in path.parents for root in roots)


def component_models(board, original, project=None):
    original = Path(original).resolve()
    executable = os.environ.get('SILK_KICAD_CLI') or models.cli_path()
    if not executable:
        return models.component_models(board)
    roots = [Path(project).resolve() if project else original.parent]
    cli = Path(executable).resolve()
    for parent in cli.parents:
        for relative in ['share/kicad/3dmodels', 'SharedSupport/3dmodels', 'KiCad.app/Contents/SharedSupport/3dmodels']:
            root = parent / relative
            if root.is_dir():
                roots.append(root.resolve())
    # No arbitrary environment roots or home-directory scanning.
    previous = board.GetFileName()
    resolver = models._resolve_model
    runner = models._run_export
    timeout = models.EXPORT_TIMEOUT
    cli_lookup=models.cli_path
    with tempfile.TemporaryDirectory(prefix='silk-model-files-', dir=Path(previous).parent) as folder:
        staged = {}
        total = 0
        def restricted(name, source, variables):
            nonlocal total
            if name.startswith('kicad-embed://'):
                embedded=name[len('kicad-embed://'):]
                if Path(embedded).name==embedded and Path(embedded).suffix.lower() in ('.step','.stp','.iges','.igs'):
                    return name
                return None
            if len(roots)>1:
                for version in range(6,12):
                    variables.setdefault('KICAD'+str(version)+'_3DMODEL_DIR',str(roots[1]))
            path = resolver(name, source, variables)
            if path is None or not inside(path, roots):
                return None
            if path in staged:
                return staged[path]
            size = path.stat().st_size
            if not size or size > MAX_FILE or total + size > MAX_TOTAL or len(staged) >= MAX_FILES:
                return None
            destination = Path(folder) / (str(len(staged)) + path.suffix.lower())
            # Bound the actual read too, in case a model changes during capture.
            with path.open('rb') as handle:
                data = handle.read(MAX_FILE + 1)
            if len(data) != size:
                return None
            destination.write_bytes(data)
            staged[path] = destination
            total += size
            return destination
        def isolated_run(command, output, log_path):
            environment={key:os.environ.get(key) for key in ['KICAD_CONFIG_HOME','KICAD_CACHE_HOME','KICAD_DOCUMENTS_HOME','KICAD_INHIBIT_SETTINGS_WRITES']}
            try:
                for key,relative in [('KICAD_CONFIG_HOME','config'),('KICAD_CACHE_HOME','cache'),('KICAD_DOCUMENTS_HOME','documents')]:
                    location=Path(folder)/relative;location.mkdir(exist_ok=True);os.environ[key]=str(location)
                os.environ['KICAD_INHIBIT_SETTINGS_WRITES']='1'
                return runner(command,output,log_path)
            finally:
                for key,value in environment.items():
                    if value is None: os.environ.pop(key,None)
                    else: os.environ[key]=value
        try:
            models.cli_path=lambda: executable
            models._run_export=isolated_run
            models.EXPORT_TIMEOUT=40
            board.SetFileName(str(original))
            models._resolve_model = restricted
            return models.component_models(board)
        finally:
            models._resolve_model = resolver
            models._run_export = runner
            models.EXPORT_TIMEOUT=timeout
            models.cli_path=cli_lookup
            board.SetFileName(previous)
