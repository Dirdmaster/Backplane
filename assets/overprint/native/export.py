#!/usr/bin/env python3
"""Export a private PCB snapshot with native fabrication, without loading the GUI plugin."""
from pathlib import Path
import sys


def main():
    if len(sys.argv) not in (3, 4, 5):
        raise ValueError('Expected a PCB snapshot and output package.')
    source, destination = map(Path, sys.argv[1:3])
    # The build copies only the reviewed exporter modules beside this entrypoint.
    module_root = Path(__file__).resolve().parent
    sys.path.insert(0, str(module_root))
    import pcbnew
    import exporter
    from compat import readable_source
    board = pcbnew.LoadBoard(str(readable_source(source)))
    if board is None:
        raise ValueError('KiCad could not load the PCB snapshot.')
    # Fabrication does not need filesystem 3D models. Do not follow model paths
    # from an untrusted board, and keep the bounded operation independent of GLB.
    def no_models(board):
        return {}, dict(version=1, status='unavailable', units='m',
            coordinates=dict(x='board-x', y='toward-front', z='board-y', origin='board-origin-at-back-surface'),
            boardThicknessMm=round(pcbnew.ToMM(board.GetDesignSettings().GetBoardThickness()), 6),
            includedReferences=[], missing=[], warnings=['This manufacturing snapshot omits external component models.'])
    if len(sys.argv) >= 4:
        import secure_models
        exporter.component_models = lambda current: secure_models.component_models(current, sys.argv[3], sys.argv[4] if len(sys.argv) == 5 else None)
    else:
        exporter.component_models = no_models
    exporter.export_board(board, destination)


if __name__ == '__main__':
    try:
        main()
    except Exception as error:
        # No source text, project paths or board secrets in errors returned to the client.
        print('Native KiCad export failed: ' + type(error).__name__, file=sys.stderr)
        raise SystemExit(1)
