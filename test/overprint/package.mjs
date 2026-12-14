// Exercise the installed distribution rather than copied integration files.
import {resolve,join} from 'node:path';
import {pathToFileURL} from 'node:url';
if(!process.env.OVERPRINT_BACKPLANE_PACKAGE)throw Error('Set OVERPRINT_BACKPLANE_PACKAGE to the unpacked overprint-backplane crate.');
export const packageRoot=resolve(process.env.OVERPRINT_BACKPLANE_PACKAGE);
export const packageAsset=name=>pathToFileURL(join(packageRoot,'assets',name));
export const nativeExporter=join(packageRoot,'native','export.py');
