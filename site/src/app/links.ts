export const REPO = 'https://github.com/tanmaysinghx/rbeaver';

/** A file of the latest release; the names are set by the scripts in `packaging/`. */
export const download = (file: string) => `${REPO}/releases/latest/download/RBeaver-${file}`;
