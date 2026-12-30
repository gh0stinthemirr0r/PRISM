// Writes down what PRISM is made of: the licenses of all components for the people who get it, and
// the same list for programs, as CycloneDX. Needs a finished interface (`npm run build`).
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const out = join(root, 'target', 'release');
const read = (...path) => readFileSync(join(root, ...path), 'utf8');

function ask(program, ...args) {
	const { status, stdout, stderr } = spawnSync(program, args, {
		cwd: root,
		encoding: 'utf8',
		maxBuffer: 1 << 28
	});
	if (status !== 0) throw new Error(`${program} ${args.join(' ')}: ${stderr}`);
	return stdout;
}

/** The texts a package brings along, also those of code from elsewhere that it contains. */
function texts(folder, depth = 3) {
	const named = /^(licen[cs]e|copying|copyright|notice|unlicense)/i;
	const beside = /^(tests?|benches|examples|fuzz|docs?|node_modules|target)$/i;
	return readdirSync(folder, { withFileTypes: true }).flatMap((entry) => {
		const path = join(folder, entry.name);
		if (entry.isDirectory()) return depth && !beside.test(entry.name) ? texts(path, depth - 1) : [];
		if (!entry.isFile() || !named.test(entry.name) || /\.(rs|[cm]?[jt]s|html)$/i.test(entry.name)) return [];
		if (statSync(path).size > 300_000) return [];
		return [readFileSync(path, 'utf8').replaceAll('\r\n', '\n').trim()].filter(Boolean);
	});
}

/** Every crate that the two programs use when they run, directly or not. */
function crates() {
	const host = /^host: (.+)$/m.exec(ask('rustc', '-vV'))[1];
	const { packages, resolve } = JSON.parse(
		ask('cargo', 'metadata', '--format-version=1', '--locked', `--filter-platform=${host}`)
	);
	const checksums = new Map(
		[...read('Cargo.lock').matchAll(/name = "(.+)"\nversion = "(.+)"\nsource = .+\nchecksum = "(.+)"/g)].map(
			([, name, version, sum]) => [`${name} ${version}`, sum]
		)
	);
	const nodes = new Map(resolve.nodes.map((node) => [node.id, node]));
	const used = new Set();
	const visit = (id) => {
		if (used.has(id)) return;
		used.add(id);
		for (const dep of nodes.get(id).deps) {
			if (dep.dep_kinds.some((k) => k.kind === null)) visit(dep.pkg);
		}
	};
	const ours = packages.filter((p) => p.source === null);
	ours.filter((p) => p.name === 'prism-cli' || p.name === 'prism-desktop').forEach((p) => visit(p.id));
	return packages
		.filter((p) => used.has(p.id) && p.source !== null)
		.map((p) => ({
			name: p.name,
			version: p.version,
			license: p.license?.replaceAll('/', ' OR ').replace(/\s+/g, ' ') ?? '',
			authors: p.authors.map((a) => a.replace(/\s*<.*>/, '')).join(', '),
			source: p.repository ?? `https://crates.io/crates/${p.name}`,
			purl: `pkg:cargo/${p.name}@${p.version}`,
			hash: { alg: 'SHA-256', content: checksums.get(`${p.name} ${p.version}`) },
			texts: texts(dirname(p.manifest_path))
		}));
}

/** What the interface contains: the code Vite found in it, and the fonts, which are no code. */
function packages() {
	const found = JSON.parse(read('ui', '.svelte-kit', 'output', 'client', '.vite', 'components.json'));
	const named = Object.keys(JSON.parse(read('ui', 'package.json')).dependencies);
	const lock = JSON.parse(read('package-lock.json')).packages;
	return [...new Set([...found.map((p) => p.name), ...named])].map((name) => {
		const { version, license, repository } = JSON.parse(read('node_modules', name, 'package.json'));
		const url = (typeof repository === 'string' ? repository : repository?.url) ?? '';
		const [, sum] = /^sha512-(.+)$/.exec(lock[`node_modules/${name}`].integrity);
		return {
			name,
			version,
			license,
			source: /^(git\+)?https:/.test(url)
				? url.replace(/^git\+/, '').replace(/\.git$/, '')
				: `https://www.npmjs.com/package/${name}`,
			purl: `pkg:npm/${name.replace('@', '%40')}@${version}`,
			hash: { alg: 'SHA-512', content: Buffer.from(sum, 'base64').toString('hex') },
			texts: texts(join(root, 'node_modules', name))
		};
	});
}

/** The standard library is part of every Rust program. */
function standardLibrary() {
	const [, version] = /^release: (.+)$/m.exec(ask('rustc', '-vV'));
	return {
		name: 'rust-std',
		version,
		license: 'MIT OR Apache-2.0',
		source: 'https://github.com/rust-lang/rust',
		purl: `pkg:generic/rust-std@${version}`,
		texts: []
	};
}

const components = [standardLibrary(), ...crates(), ...packages()].sort(
	(a, b) => a.name.localeCompare(b.name, 'en') || a.version.localeCompare(b.version, 'en')
);

// Some packages only name their license. Then the text comes from another one of the same project,
// or it is the text that everybody uses.
const usual = {
	'Apache-2.0': /^\s*Apache License\s+Version 2\.0/i,
	'BSL-1.0': /^\s*Boost Software License/i,
	MIT: /^\s*Permission is hereby granted, free of charge/i,
	'MPL-2.0': /^\s*Mozilla Public License/i
};
const complete = components.filter((c) => c.texts.length);
for (const c of components.filter((c) => !c.texts.length)) {
	const relative = complete.find((o) => o.source === c.source && o.license === c.license);
	const known = Object.keys(usual).filter((id) => c.license.split(/[ ()]+/).includes(id));
	const found = known.map((id) => complete.flatMap((o) => o.texts).find((t) => usual[id].test(t)));
	c.texts = relative?.texts ?? found.filter(Boolean);
	c.borrowed = true;
	if (!c.texts.length) throw new Error(`There is no license text for ${c.name} (${c.license})`);
}

// Most components share a few texts, which are printed once.
const shelf = new Map();
for (const component of components) {
	component.numbers = [...new Set(component.texts)].map((text) => {
		const key = createHash('sha256').update(text.replace(/\s+/g, ' ')).digest('hex');
		if (!shelf.has(key)) shelf.set(key, { number: shelf.size + 1, text, users: [] });
		const entry = shelf.get(key);
		entry.users.push(`${component.name} ${component.version}`);
		return entry.number;
	});
}
const { version } = JSON.parse(read('package.json'));
const line = '─'.repeat(100);
const notices = [
	`PRISM ${version} contains the components below. Thank you to everybody who wrote them.`,
	'The numbers lead to the license texts that follow. The source code of each component is at its address.',
	'',
	...components.map((c) => {
		const by = c.borrowed && c.authors ? `\n    by ${c.authors}` : '';
		return `${c.name} ${c.version}${by}\n    ${c.license || 'see text'} [${c.numbers.join(', ')}]\n    ${c.source}`;
	}),
	...[...shelf.values()].map(({ number, text, users }) => {
		return `\n${line}\n[${number}] ${users.join(', ')}\n${line}\n\n${text}`;
	})
].join('\n');

// The license of the fonts has no name that CycloneDX knows.
const licenses = (name) =>
	name === 'UFL-1.0' ? [{ license: { name: 'Ubuntu Font Licence 1.0' } }] : [{ expression: name }];
const list = {
	bomFormat: 'CycloneDX',
	specVersion: '1.6',
	version: 1,
	metadata: {
		component: {
			type: 'application',
			'bom-ref': `pkg:generic/prism@${version}`,
			name: 'PRISM',
			version,
			licenses: [{ expression: 'MIT' }]
		}
	},
	components: components.map((c) => ({
		type: 'library',
		'bom-ref': c.purl,
		name: c.name,
		version: c.version,
		...(c.license && { licenses: licenses(c.license) }),
		...(c.hash?.content && { hashes: [c.hash] }),
		purl: c.purl,
		externalReferences: [{ type: 'website', url: c.source }]
	}))
};

mkdirSync(out, { recursive: true });
writeFileSync(join(out, 'THIRD-PARTY-NOTICES.txt'), `${notices}\n`);
writeFileSync(join(out, 'prism.cdx.json'), `${JSON.stringify(list, null, 1)}\n`);
console.log(`${components.length} components, ${shelf.size} license texts`);
