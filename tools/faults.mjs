// Switches off one safety rule at a time and looks whether a test notices. The rules, and what
// goes wrong without them, are in faults.txt.
//
//   npm run faults                       all of them
//   npm run faults -- approval backup    those with one of these words in the name
import { spawn, spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { availableParallelism } from 'node:os';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
// The code with the faults never leaves this folder. Git ignores it, and `cargo clean` removes it.
const copy = join(root, 'target', 'faults');
// Tests that are stopped cannot tidy up.
const temp = join(root, 'target', 'faults-temp');
const MINUTES = 5;

function stop(why) {
	console.error(why);
	process.exit(1);
}

function read(text) {
	const faults = [];
	for (const [i, line] of text.split(/\r?\n/).entries()) {
		if (!line.trim() || line.startsWith('#')) continue;
		const fault = faults.at(-1);
		const name = /^([a-z-]+): (.+)$/.exec(line);
		const place = /^in (\S+), noticed by (.+)$/.exec(line);
		const part = /^([-+ ]) (.+)$/.exec(line);
		if (name) faults.push({ name: name[1], what: name[2], lines: [] });
		else if (place && fault) {
			fault.file = place[1];
			fault.tests = place[2].split(', ').map((t) => t.split(' '));
		} else if (part && fault?.file) fault.lines.push({ sign: part[1], text: part[2].trim() });
		else stop(`tools/faults.txt, line ${i + 1}, is not part of an entry: ${line}`);
	}
	return faults;
}

/** Put one fault into the lines of a file, behind its switch. */
function plant(code, { name, file, lines }) {
	const text = (wanted) => lines.filter((l) => wanted.includes(l.sign)).map((l) => l.text);
	const [before, after] = [text('- '), text('+ ')];
	const places = code.flatMap((_, at) => (before.every((l, i) => code[at + i]?.trim() === l) ? [at] : []));
	if (places.length !== 1) {
		stop(`${name} fits ${places.length} places in ${file}. The code has changed: correct tools/faults.txt.`);
	}
	const planted = after.map((l) => l.replaceAll('FAULT', `crate::fault("${name}")`));
	return code.toSpliced(places[0], before.length, ...planted);
}

/** Only what has changed is written, so that Cargo builds only that. */
function put(name, content) {
	const path = join(copy, name);
	const data = Buffer.from(content);
	if (existsSync(path) && readFileSync(path).equals(data)) return;
	mkdirSync(dirname(path), { recursive: true });
	writeFileSync(path, data);
}

function prepare(faults) {
	const parts = ['Cargo.toml', 'Cargo.lock', 'crates', 'apps/desktop/Cargo.toml', 'apps/desktop/build.rs'];
	const files = [...parts, 'apps/desktop/src'].flatMap((part) => {
		const path = join(root, part);
		if (statSync(path).isFile()) return [part];
		return readdirSync(path, { recursive: true, withFileTypes: true })
			.filter((f) => f.isFile())
			.map((f) => relative(root, join(f.parentPath, f.name)).replaceAll('\\', '/'));
	});
	if (existsSync(copy)) {
		for (const f of readdirSync(copy, { recursive: true, withFileTypes: true })) {
			const path = join(f.parentPath, f.name);
			if (f.isFile() && !files.includes(relative(copy, path).replaceAll('\\', '/'))) rmSync(path);
		}
	}
	for (const { name, file } of faults) if (!files.includes(file)) stop(`${name}: there is no ${file}.`);
	for (const file of files) {
		const planted = faults.filter((f) => f.file === file);
		const roots = ['crates/prism-core/src/lib.rs', 'crates/prism-engine/src/lib.rs'];
		if (!planted.length && !roots.includes(file)) {
			put(file, readFileSync(join(root, file)));
			continue;
		}
		const code = planted.reduce(plant, readFileSync(join(root, file), 'utf8').split('\n'));
		if (roots.includes(file)) {
			code.push('pub(crate) fn fault(name: &str) -> bool {');
			code.push('    std::env::var("PRISM_FAULT").is_ok_and(|v| v == name)\n}\n');
		}
		put(file, code.join('\n'));
	}
}

/** Where the programs with the tests are, by the name they have in faults.txt. */
function build() {
	const args = ['test', '--no-run', '--locked', '-p', 'prism-core', '-p', 'prism-engine'];
	// Cargo does not tell the packages here from the real ones, only from those with other settings.
	// With the same ones, the next `cargo test` would run these programs, whatever changed since.
	for (const name of ['core', 'engine', 'lab']) {
		args.push('--config', `profile.dev.package.prism-${name}.debug=false`);
	}
	const { status, stdout } = spawnSync('cargo', [...args, '--message-format=json-render-diagnostics'], {
		cwd: copy,
		env: { ...process.env, CARGO_TARGET_DIR: join(root, 'target') },
		stdio: ['ignore', 'pipe', 'inherit'],
		encoding: 'utf8',
		maxBuffer: 2 ** 28
	});
	if (status !== 0) stop('The code with the faults could not be built.');
	const programs = {};
	for (const line of stdout.split('\n').filter((l) => l.startsWith('{'))) {
		const { executable, target, profile } = JSON.parse(line);
		if (!executable || !profile?.test) continue;
		const name = { prism_core: 'core', prism_engine: 'engine' }[target.name] ?? target.name;
		const list = spawnSync(executable, ['--list'], { encoding: 'utf8' }).stdout;
		programs[name] = {
			executable,
			crate: name === 'core' ? 'prism-core' : 'prism-engine',
			tests: [...list.matchAll(/^(\S+): test$/gm)].map((m) => m[1])
		};
	}
	return programs;
}

/** An entry that names no test would look like a rule without one. */
function compare(faults, programs) {
	for (const { name, tests } of faults) {
		for (const [where, ...words] of tests) {
			const names = programs[where]?.tests ?? [];
			if (names.some((t) => !words.length || words.some((w) => t.includes(w)))) continue;
			stop(`${name}: no test in ${where} has ${words.join(' or ')} in its name. Correct tools/faults.txt.`);
		}
	}
}

/** The first test that fails while `fault` is switched on. Then the others do not matter. */
function firstFailure({ executable, crate }, words, fault = '') {
	return new Promise((done) => {
		let out = '';
		let failed;
		const tests = spawn(executable, words, {
			cwd: join(copy, 'crates', crate),
			env: {
				...process.env,
				...{ TEMP: temp, TMP: temp, TMPDIR: temp },
				PRISM_FAULT: fault,
				// Nobody needs the smallest example of a fault that was planted.
				PROPTEST_MAX_SHRINK_ITERS: '0',
				PROPTEST_DISABLE_FAILURE_PERSISTENCE: 'true'
			},
			stdio: ['ignore', 'pipe', 'ignore'],
			timeout: MINUTES * 60_000
		});
		tests.stdout.setEncoding('utf8').on('data', (text) => {
			out += text;
			failed ??= /^test (\S+) .*FAILED$/m.exec(out)?.[1];
			if (failed) tests.kill();
		});
		tests.on('error', (e) => stop(`${executable} could not be started: ${e.message}`));
		tests.on('close', (code, signal) => {
			if (signal) failed ??= `a test that did not end within ${MINUTES} minutes`;
			else if (code !== 0) failed ??= `a crash with code ${code}`;
			done(failed);
		});
	});
}

const faults = read(readFileSync(join(root, 'tools', 'faults.txt'), 'utf8'));
const words = process.argv.slice(2);
const chosen = faults.filter((f) => !words.length || words.some((w) => f.name.includes(w)));
if (!chosen.length) stop(`No fault has ${words.join(' or ')} in its name.`);

prepare(faults);
const programs = build();
compare(faults, programs);
rmSync(temp, { recursive: true, force: true });
mkdirSync(temp);
const start = Date.now();
for (const program of Object.values(programs)) {
	const failed = await firstFailure(program, []);
	if (failed) stop(`${failed} fails without any fault. Correct that first.`);
}
console.log(`Without a fault, every test passes. Now ${chosen.length} faults, one after the other.\n`);

const missed = [];
const waiting = [...chosen];
async function work() {
	for (let fault = waiting.shift(); fault; fault = waiting.shift()) {
		let by;
		for (const [where, ...filter] of fault.tests) {
			by ??= await firstFailure(programs[where], filter, fault.name);
		}
		if (!by) missed.push(fault);
		console.log(`${fault.name.padEnd(22)}${by ? `noticed by ${by.split('::').at(-1)}` : 'NOT NOTICED'}`);
	}
}
// Every program already uses several processors.
await Promise.all(Array.from({ length: Math.max(1, Math.min(6, availableParallelism() >> 2)) }, work));
rmSync(temp, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });

for (const { name, what } of missed) console.log(`\nNo test notices ${name}: ${what}`);
const minutes = ((Date.now() - start) / 60_000).toFixed(1);
console.log(`\n${chosen.length - missed.length} of ${chosen.length} faults noticed, in ${minutes} minutes.`);
process.exitCode = missed.length ? 1 : 0;
