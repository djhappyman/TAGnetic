export function folderPathKey(path, windows) {
  const name = windows ? path.replace(/\\/g, '/') : path;
  return name.replace(/\/+$/, '') || '/';
}

export function isWithinFolder(path, folder, windows) {
  const key = folderPathKey(folder, windows);
  return folderPathKey(path, windows).startsWith(key === '/' ? '/' : key + '/');
}
