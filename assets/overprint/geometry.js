// Keep assembled data only when its saved-file provenance still matches.
export function losesComponentModels(previous, next) {
  if (!previous.models?.glb) return false;
  if (!next.models?.glb) return true;
  const included = new Set(next.models.includedReferences);
  return previous.models.includedReferences.some(reference => !included.has(reference));
}
export function retainMatchingModels(previous, next) {
  const before = previous.sourceSnapshot, after = next.sourceSnapshot;
  if (losesComponentModels(previous, next) && before?.sourceHash && before.sourceHash === after?.sourceHash
    && before.boardId === before.sourceHash && after.boardId === after.sourceHash) return {...next, models:previous.models};
  return next;
}
export const modelRefreshMessage = 'This PCB refresh cannot resolve the saved component models. Sync from KiCad, or refresh explicitly after backing up the artwork and models.';
