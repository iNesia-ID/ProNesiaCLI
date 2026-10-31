// Explain observed engine errors; never retry or rewrite a mutating command.
export const STUDIO_API_RULE = 'Studio API discipline: never guess members. CreateEditableMeshFromPartAsync is unavailable in the reported Studio; for an existing MeshPart use documented AssetService:CreateEditableMeshAsync(meshPart.MeshContent), with pcall and nil checks. This is not arbitrary Part/Union conversion. Before pairs/ipairs assert the value is a table; JSON strings need JSONDecode plus shape validation. Hosted storage is internal: use list/read/manage_hosted_plugin, not direct Plugin settings traversal. Before CSG, check operands descend from game; newly created temporary operands belong in a tracked Workspace folder. Preserve originals until successful results are parented. After an error inspect its cause and actual state; do not repeat the same failing command or assume failed mutations were rolled back.';

export function studioErrorHint(message) {
  const value = String(message);
  if (/invalid argument #1 to ['"](?:i?pairs)['"].*table expected, got string/i.test(value)) {
    return 'pairs/ipairs received a string. Inspect the exact failing variable (type/typeof). If it is JSON, JSONDecode it and assert the decoded result is a table before iterating. Do not decode arbitrary strings or iterate raw hosted-library settings; use hosted plugin tools. Request the failing source line if unavailable.';
  }
  if (/CSG API requires at least one object to be linked to a DataModel/i.test(value)) {
    return 'CSG operands are detached from the DataModel. Check IsDescendantOf(game); put temporary operands in a Workspace staging folder and register cleanup. Keep original objects until CSG succeeds and the results have been parented. Do not delete inputs or retry unchanged code.';
  }
  if (/CreateEditableMeshFromPartAsync.*not a valid member/i.test(value)) {
    return 'The requested AssetService member is unavailable. For a MeshPart, use the documented CreateEditableMeshAsync(meshPart.MeshContent) with pcall and nil handling. Ordinary Parts and UnionOperations cannot be treated as MeshParts. Inspect the target class and choose a supported workflow; do not simply rename the method while retaining a Part argument.';
  }
  return '';
}

export function explainStudioError(message) {
  const original = String(message);
  const hint = studioErrorHint(original);
  return hint ? `${original}\nProNesia diagnosis: ${hint}` : original;
}
