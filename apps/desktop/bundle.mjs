// Builds the installers. The command line program goes into them too, because people who only
// approve changes need nothing else.
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { copyFileSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { basename, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const release = join(root, 'target', 'release');
const bundle = join(release, 'bundle');
const windows = process.platform === 'win32';

function run(program, args, cwd = root) {
	const { status } = spawnSync(program, args, { stdio: 'inherit', cwd });
	if (status !== 0) process.exit(status ?? 1);
}

// Without their wrappers, which only a shell can start on Windows.
const npm = process.env.npm_execpath;
const tauri = fileURLToPath(import.meta.resolve('@tauri-apps/cli/tauri.js'));
if (!npm) {
	console.error('Start this with `npm run bundle`.');
	process.exit(1);
}

rmSync(bundle, { recursive: true, force: true });
run('node', [npm, 'run', 'build']);
run('cargo', ['build', '--release', '--locked', '-p', 'prism-cli']);
run('node', ['apps/desktop/components.mjs']);
const config = windows ? 'bundle.windows.json' : 'bundle.json';
run('node', [tauri, 'build', '--config', config, ...process.argv.slice(2)], join(root, 'apps', 'desktop'));

// What belongs beside the installers: what is in them, and how to tell that they are complete.
const made = readdirSync(bundle, { recursive: true })
	.map((name) => join(bundle, name))
	.filter((path) => /\.(msi|exe|dmg|deb|rpm|AppImage)$/.test(path) && statSync(path).isFile());
copyFileSync(join(release, 'prism.cdx.json'), join(bundle, 'prism.cdx.json'));
const sums = made.sort().map((path) => {
	const sum = createHash('sha256').update(readFileSync(path)).digest('hex');
	// Without its folder, because the page of a release has none.
	return `${sum}  ${basename(path)}\n`;
});
writeFileSync(join(bundle, 'SHA256SUMS.txt'), sums.join(''));
console.log(sums.join(''));
