"""Synthetic native fixture with an outline, copper and a plated hole."""
from pathlib import Path
import sys
import pcbnew as p
board=p.BOARD()
points=[(0,0),(40,0),(40,30),(0,30),(0,0)]
for start,end in zip(points,points[1:]):
    edge=p.PCB_SHAPE(board)
    edge.SetShape(p.SHAPE_T_SEGMENT)
    edge.SetStart(p.VECTOR2I(p.FromMM(start[0]),p.FromMM(start[1])))
    edge.SetEnd(p.VECTOR2I(p.FromMM(end[0]),p.FromMM(end[1])))
    edge.SetLayer(p.Edge_Cuts)
    edge.SetWidth(p.FromMM(.05))
    board.Add(edge)
via=p.PCB_VIA(board)
via.SetPosition(p.VECTOR2I(p.FromMM(10),p.FromMM(10)))
via.SetWidth(p.FromMM(1.6))
via.SetDrill(p.FromMM(.8))
via.SetLayerPair(p.F_Cu,p.B_Cu)
board.Add(via)
track=p.PCB_TRACK(board)
track.SetStart(p.VECTOR2I(p.FromMM(10),p.FromMM(10)))
track.SetEnd(p.VECTOR2I(p.FromMM(25),p.FromMM(10)))
track.SetLayer(p.F_Cu)
track.SetWidth(p.FromMM(.5))
board.Add(track)
p.SaveBoard(str(Path(sys.argv[1])),board)
