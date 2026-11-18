const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const os = require("node:os");
const crypto = require("node:crypto");
// Exercise the exact privileged workflow code with inert GitHub calls and fixture bytes.
// Fail if its layout changes instead of accidentally testing an empty/stale copy.
const workflow = fs.readFileSync(
  path.join(__dirname, "../.github/workflows/release.yml"),
  "utf8",
);
function workflowScript(jobName) {
  const marker = `\n  ${jobName}:\n`;
  const start = workflow.indexOf(marker);
  assert.notEqual(start, -1, `Missing ${jobName} job`);
  const remaining = workflow.slice(start + marker.length);
  const nextJob = remaining.search(/\n  [a-z][a-z-]*:\n/);
  const job = nextJob < 0 ? remaining : remaining.slice(0, nextJob);
  const blockMarker = "          script: |\n";
  const blockStart = job.indexOf(blockMarker);
  assert.notEqual(blockStart, -1, `Missing inline script in ${jobName}`);
  assert.equal(
    job.indexOf(blockMarker, blockStart + blockMarker.length),
    -1,
    `Ambiguous scripts in ${jobName}`,
  );
  const lines = [];
  for (const line of job.slice(blockStart + blockMarker.length).split("\n")) {
    if (line === "") lines.push("");
    else if (line.startsWith("            ")) lines.push(line.slice(12));
    else break;
  }
  assert.ok(lines.join("\n").trim(), `Empty ${jobName} script`);
  return lines.join("\n");
}
const scripts = {
  gates: workflowScript("gates"),
  publish: workflowScript("publish"),
};
const execute = (source) =>
  new Function(
    "github",
    "context",
    "core",
    "require",
    "process",
    `return (async () => {${source}\n})();`,
  );
const sha = "a".repeat(40),
  context = {
    sha,
    repo: { owner: "qqrm", repo: "traffic-monitor-battery-plugin-rs" },
    runId: 123,
    eventName: "workflow_dispatch",
  };
const hash = (bytes) => crypto.createHash("sha256").update(bytes).digest("hex");
const absent = () => {
  throw Object.assign(new Error("absent"), { status: 404 });
};
function publication() {
  const temporary = fs.mkdtempSync(path.join(os.tmpdir(), "wb-release-case-"));
  const directory = path.join(temporary, "traffic-plugin-publication");
  fs.mkdirSync(directory);
  const names = [
    "traffic-monitor-battery-0.1.0-windows-x86_64.zip",
    "traffic-monitor-battery-0.1.0-source.zip",
    "headsetcontrol-4.3.0.tar.gz",
    "host-acceptance.json",
    "package-acceptance.json",
    "ci-gates.json",
    "SHA256SUMS",
  ];
  const files = names.map((name) => {
    const bytes = Buffer.from(`fixture ${name}`);
    fs.writeFileSync(path.join(directory, name), bytes);
    return { name, size: bytes.length, sha256: hash(bytes) };
  });
  const manifest = {
    schema: 1,
    source_sha: sha,
    version: "0.1.0",
    tag: "v0.1.0",
    run_id: "123",
    files,
  };
  const env = {
    RUNNER_TEMP: temporary,
    SOURCE_SHA: sha,
    RELEASE_VERSION: "0.1.0",
    RELEASE_TAG: "v0.1.0",
  };
  const rewrite = () => {
    const bytes = Buffer.from(JSON.stringify(manifest));
    fs.writeFileSync(path.join(directory, "manifest.json"), bytes);
    env.MANIFEST_SHA = hash(bytes);
  };
  rewrite();
  const mutations = [];
  const rest = {
    repos: {
      get: async () => ({ data: { private: true, full_name: "qqrm/traffic-monitor-battery-plugin-rs" } }),
      getReleaseByTag: absent,
      createRelease: async (args) => {
        mutations.push(["release", args]);
        return { data: { id: 1, html_url: "draft" } };
      },
      listReleaseAssets: async () => {},
      uploadReleaseAsset: async (args) => {
        mutations.push(["asset", args.name]);
        return { data: {} };
      },
    },
    git: {
      getRef: absent,
      createRef: async (args) => {
        mutations.push(["tag", args]);
        return { data: { object: { type: "commit", sha } } };
      },
      getTag: async () => {
        throw Error("unexpected");
      },
    },
  };
  const github = { rest, paginate: async () => [] };
  return {
    temporary,
    directory,
    manifest,
    env,
    rewrite,
    mutations,
    rest,
    github,
    cleanup: () => fs.rmSync(temporary, { recursive: true, force: true }),
  };
}
(async () => {
  let passed = 0;
  const rejectCases = [
    [
      "source mismatch",
      (f) => {
        f.manifest.source_sha = "b".repeat(40);
        f.rewrite();
      },
    ],
    [
      "manifest digest mismatch",
      (f) => {
        fs.appendFileSync(path.join(f.directory, "manifest.json"), " ");
      },
    ],
    [
      "asset digest mismatch",
      (f) => {
        fs.writeFileSync(
          path.join(f.directory, f.manifest.files[0].name),
          Buffer.alloc(f.manifest.files[0].size),
        );
      },
    ],
    [
      "missing host acceptance evidence",
      (f) => {
        const file = f.manifest.files.splice(3, 1)[0];
        fs.unlinkSync(path.join(f.directory, file.name));
        f.rewrite();
      },
    ],
    [
      "unlisted asset",
      (f) => fs.writeFileSync(path.join(f.directory, "extra.exe"), "x"),
    ],
    [
      "path traversal",
      (f) => {
        f.manifest.files[0].name = "../escape";
        f.rewrite();
      },
    ],
    [
      "duplicate asset",
      (f) => {
        f.manifest.files.push({ ...f.manifest.files[0] });
        f.rewrite();
      },
    ],
    [
      "different repository",
      (f) => {
        f.rest.repos.get = async () => ({ data: { private: false, full_name: "someone/else" } });
      },
    ],
    [
      "different existing tag",
      (f) => {
        f.rest.git.getRef = async () => ({
          data: { object: { type: "commit", sha: "b".repeat(40) } },
        });
      },
    ],
    [
      "published release",
      (f) => {
        f.rest.git.getRef = async () => ({
          data: { object: { type: "commit", sha } },
        });
        f.rest.repos.getReleaseByTag = async () => ({
          data: { id: 1, draft: false, target_commitish: sha },
        });
      },
    ],
  ];
  for (const [name, change] of rejectCases) {
    const f = publication();
    try {
      change(f);
      await assert.rejects(
        execute(scripts.publish)(f.github, context, { notice() {} }, require, {
          env: f.env,
        }),
      );
      assert.equal(f.mutations.length, 0, name);
      passed++;
      console.log(`PASS rejection: ${name}`);
    } finally {
      f.cleanup();
    }
  }
  const f = publication();
  try {
    await execute(scripts.publish)(
      f.github,
      context,
      { notice() {} },
      require,
      { env: f.env },
    );
    assert.equal(f.mutations.filter((x) => x[0] === "asset").length, 8);
    assert.equal(f.mutations.find((x) => x[0] === "release")[1].draft, true);
    assert.equal(f.mutations.find((x) => x[0] === "tag")[1].sha, sha);
    passed++;
    console.log("PASS valid draft and eight bound assets");
  } finally {
    f.cleanup();
  }
  const gateRun = {
    id: 2,
    head_sha: sha,
    event: "push",
    status: "completed",
    conclusion: "success",
    run_attempt: 1,
  };
  function gateFixture() {
    const outputs = {};
    const rest = {
      repos: {
        get: async () => ({ data: { private: true, full_name: "qqrm/traffic-monitor-battery-plugin-rs" } }),
        compareCommits: async () => ({ data: { status: "identical" } }),
      },
      actions: {
        listWorkflowRuns: async (args) => ({
          data: {
            workflow_runs: [
              { ...gateRun, id: args.workflow_id === "ci.yml" ? 2 : 3 },
            ],
          },
        }),
        listJobsForWorkflowRun: async () => {},
      },
    };
    const github = {
      rest,
      paginate: async (method, args) => [
        {
          name: args.run_id === 2 ? "ci-gate" : "workflow-security-gate",
          conclusion: "success",
        },
      ],
    };
    return {
      outputs,
      rest,
      github,
      core: {
        setOutput(k, v) {
          outputs[k] = v;
        },
      },
      env: { EXPECTED_SHA: sha },
    };
  }
  for (const [name, change] of [
    [
      "wrong selected SHA",
      (f) => {
        f.env.EXPECTED_SHA = "b".repeat(40);
      },
    ],
    [
      "latest failed run despite older green",
      (f) => {
        f.rest.actions.listWorkflowRuns = async () => ({
          data: {
            workflow_runs: [
              { ...gateRun, id: 3, conclusion: "failure" },
              { ...gateRun, id: 2 },
            ],
          },
        });
      },
    ],
    [
      "foreign head SHA",
      (f) => {
        f.rest.actions.listWorkflowRuns = async () => ({
          data: { workflow_runs: [{ ...gateRun, head_sha: "b".repeat(40) }] },
        });
      },
    ],
    [
      "failed aggregate gate",
      (f) => {
        f.github.paginate = async () => [
          { name: "ci-gate", conclusion: "failure" },
        ];
      },
    ],
    [
      "source outside main",
      (f) => {
        f.rest.repos.compareCommits = async () => ({
          data: { status: "diverged" },
        });
      },
    ],
  ]) {
    const f = gateFixture();
    change(f);
    await assert.rejects(
      execute(scripts.gates)(f.github, context, f.core, require, {
        env: f.env,
      }),
    );
    assert.equal(Object.keys(f.outputs).length, 0);
    passed++;
    console.log(`PASS gate rejection: ${name}`);
  }
  const g = gateFixture();
  await execute(scripts.gates)(g.github, context, g.core, require, {
    env: g.env,
  });
  assert.equal(g.outputs.source_sha, sha);
  assert.equal(JSON.parse(g.outputs.evidence).length, 2);
  passed++;
  console.log("PASS both exact main gates");
  console.log(`TOTAL ${passed} release integrity cases passed`);
})().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
