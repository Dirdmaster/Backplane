"""Synthetic board with one local model, for native sync/export regression tests."""
from pathlib import Path
import sys
import pcbnew as p
source, model, x, y, angle, back = sys.argv[1:]
board=p.LoadBoard(source)
fp=p.FOOTPRINT(board)
fp.SetReference('R1')
fp.SetPosition(p.VECTOR2I(p.FromMM(float(x)),p.FromMM(float(y))))
fp.SetOrientationDegrees(float(angle))
entry=p.FP_3DMODEL();entry.m_Filename=model;entry.m_Show=True
fp.Models().push_back(entry)
board.Add(fp)
if back=='back': fp.Flip(fp.GetPosition(),False)
p.SaveBoard(source,board)
