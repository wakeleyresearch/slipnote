"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");

const { detectSecrets, redactSecrets, guardNote, ruleIds } = require("../secretDetector.js");
const { fixtures, gen, ALNUM, HEX, BASE64 } = require("./fakeSecrets.js");

function inText(ruleId) {
  const fixture = fixtures[ruleId];
  return `before ${fixture.prefix || ""}${fixture.value} after`;
}

test("every rule has a fixture", () => {
  assert.deepEqual([...ruleIds].sort(), Object.keys(fixtures).sort());
});

for (const ruleId of Object.keys(fixtures)) {
  test(`detects and redacts ${ruleId}`, () => {
    const fixture = fixtures[ruleId];
    const text = inText(ruleId);

    const findings = detectSecrets(text);
    assert.equal(findings.length, 1, "exactly one finding");
    assert.equal(findings[0].rule, ruleId);
    assert.equal(findings[0].field, fixture.field);
    assert.equal(text.slice(findings[0].start, findings[0].end), fixture.value, "span covers the value only");

    const redacted = redactSecrets(text);
    assert.ok(!redacted.text.includes(fixture.value), "value is gone from the text");
    assert.ok(redacted.text.includes(`[redacted: ${findings[0].label}]`));
    assert.ok(!JSON.stringify(redacted.findings).includes(fixture.value), "findings do not carry the value");
    assert.equal(redacted.findings[0].start, undefined, "stored findings have no span");
  });
}

// A highlighted key is followed by prose punctuation or URL syntax at least
// as often as by a quote or a space.
const BOUNDARIES = [
  ["", "."],
  ["", ","],
  ["", ";"],
  ["", ":"],
  ["(", ")"],
  ["[", "]"],
  ["<code>", "</code>"],
  ["\"", "\""],
  ["'", "'"],
  ["", "&next=1"],
  ["", "?"],
  ["", "!"]
];

for (const ruleId of Object.keys(fixtures)) {
  test(`${ruleId} is redacted whatever follows it`, () => {
    const fixture = fixtures[ruleId];
    const prefix = fixture.prefix || "";
    const label = detectSecrets(inText(ruleId))[0].label;

    for (const [open, close] of BOUNDARIES) {
      const redacted = redactSecrets(`see ${open}${prefix}${fixture.value}${close} more`);
      assert.equal(
        redacted.text,
        `see ${open}${prefix}[redacted: ${label}]${close} more`,
        `between ${JSON.stringify(open)} and ${JSON.stringify(close)}`
      );
    }

    const atEnd = redactSecrets(`see ${prefix}${fixture.value}`);
    assert.equal(atEnd.text, `see ${prefix}[redacted: ${label}]`, "at the end of the text");
  });
}

for (const ruleId of Object.keys(fixtures).filter((id) => !fixtures[id].fixedLength)) {
  test(`${ruleId} leaves no remnant when the token is longer than expected`, () => {
    const fixture = fixtures[ruleId];
    const prefix = fixture.prefix || "";
    const tail = gen(12, fixture.tailCharset || ALNUM);

    const redacted = redactSecrets(`see ${prefix}${fixture.value}${tail}, then more`);
    assert.equal(redacted.findings.length, 1);
    assert.ok(!redacted.text.includes(tail), "tail is gone");
    assert.ok(redacted.text.startsWith(`see ${prefix}[redacted: `), redacted.text.slice(0, 60));
    assert.ok(redacted.text.endsWith("], then more"), redacted.text.slice(-30));
  });
}

test("labelled random values of common key shapes are caught", () => {
  const shapes = [
    ["32 hex", () => gen(32, HEX), 0.99],
    ["64 hex", () => gen(64, HEX), 0.99],
    ["32 alphanumeric", () => gen(32), 0.99],
    ["40 alphanumeric", () => gen(40), 0.99],
    ["40 base64", () => gen(40, BASE64), 0.98],
    ["20 alphanumeric", () => gen(20), 0.93]
  ];
  for (const [name, make, floor] of shapes) {
    const total = 2000;
    let caught = 0;
    for (let i = 0; i < total; i += 1) {
      const value = make();
      const redacted = redactSecrets(`api_secret=${value}`);
      if (redacted.findings.length === 1 && !redacted.text.includes(value)) {
        caught += 1;
      }
    }
    assert.ok(caught / total >= floor, `${name}: caught ${caught} of ${total}`);
  }
});

// The content script saves a selection while it is still growing, so a token
// usually arrives cut short before it arrives whole.
for (const ruleId of Object.keys(fixtures).filter((id) => !fixtures[id].fixedLength)) {
  test(`${ruleId} is redacted when the selection stops short`, () => {
    const fixture = fixtures[ruleId];
    const prefix = fixture.prefix || "";
    const { value } = fixture;
    const cuts = {
      "one character short": value.slice(0, -1),
      "four characters short": value.slice(0, -4),
      "two thirds": value.slice(0, Math.ceil((value.length * 2) / 3))
    };

    for (const [name, cut] of Object.entries(cuts)) {
      const redacted = redactSecrets(`see ${prefix}${cut} more`);
      assert.equal(redacted.findings.length, 1, name);
      for (const piece of [cut.slice(0, 16), cut.slice(-16)]) {
        assert.ok(!redacted.text.includes(piece), `${name}: no part of the token is left`);
      }
      assert.ok(redacted.text.endsWith("] more"), `${name}: ${redacted.text.slice(-24)}`);
    }
  });
}

test("a GitLab token with a checksum suffix is redacted whole or cut short", () => {
  const token = "gl" + "pat-" + gen(40) + "." + gen(9, "abcdefghijklmnopqrstuvwxyz0123456789");
  for (const cut of [token, token.slice(0, -1), token.slice(0, -5), token.slice(0, -8), token.slice(0, -9), token.slice(0, 30)]) {
    const redacted = redactSecrets(`GITLAB_TOKEN=${cut}, then more`);
    // A cut that ends on the separating dot leaves that dot: on its own it is
    // a full stop, not part of a secret.
    const loneDot = cut.endsWith(".") ? "." : "";
    assert.equal(
      redacted.text,
      `GITLAB_TOKEN=[redacted: GitLab personal access token]${loneDot}, then more`,
      `${cut.length} of ${token.length} characters`
    );
  }
});

test("a private key without its END line is redacted to the end of the key", () => {
  const lines = [gen(64), gen(64), gen(64), gen(30) + "=="];
  const header = "-----BEGIN " + "PRIVATE KEY-----";

  const cutMidLine = redactSecrets(`${header} ${lines[0]} ${lines[1]} ${lines[2].slice(0, 41)}`);
  assert.equal(cutMidLine.text, "[redacted: private key]");

  const noFooter = redactSecrets(`key: ${header} ${lines.join(" ")}`);
  assert.equal(noFooter.text, "key: [redacted: private key]");

  const oneShortLine = redactSecrets(`${header} ${lines[0].slice(0, 30)}`);
  assert.equal(oneShortLine.text, "[redacted: private key]");

  const thenProse = redactSecrets(`${header} ${lines[0]} ${lines[1]} and then it was cut off.`);
  assert.equal(thenProse.text, "[redacted: private key] and then it was cut off.");
});

test("mentioning a private key header in prose is not a private key", () => {
  const samples = [
    "Look for -----BEGIN " + "PRIVATE KEY----- in the file and check its permissions.",
    "The block sits between -----BEGIN " + "RSA PRIVATE KEY----- and -----END " + "RSA PRIVATE KEY----- lines."
  ];
  for (const sample of samples) {
    assert.equal(redactSecrets(sample).text, sample);
  }
});

test("a quoted value is redacted up to its closing quote", () => {
  const head = gen(18);
  const rest = gen(10);
  for (const quote of ["\"", "'", "`"]) {
    const redacted = redactSecrets(`api_secret=${quote}${head}!${rest}#${rest}${quote} end`);
    assert.equal(redacted.text, `api_secret=${quote}[redacted: secret value]${quote} end`);
  }
});

test("known prefixes followed by ordinary words are left alone", () => {
  const samples = [
    "npm_package_name and npm_config_user_agent are set by the CLI",
    "process.env.npm_lifecycle_event === 'prepublishOnly'",
    "from huggingface_hub import hf_hub_download",
    "hf_transformersPipelineConfiguration is the class name",
    "Mail from SG.example-domain.com.sg was rejected",
    "SG.international-shipping-rates.pdf is attached",
    "<div class=\"sk-admin-dashboard-container\">",
    "sk-proj-management-overview-page",
    "github_pat_placeholder",
    "github_pat_yourtokengoeshere",
    "export GITHUB_TOKEN=ghp_yourtokengoeshere",
    "glpat-your-token-goes-here",
    "ghs_installationtokenexample",
    "dop_v1_placeholder",
    "sk_live_yourstripekeyhere"
  ];
  for (const sample of samples) {
    const redacted = redactSecrets(sample);
    assert.equal(redacted.findings.length, 0, sample);
    assert.equal(redacted.text, sample);
  }
});

test("a very long assigned value is redacted whole", () => {
  const value = gen(400);
  const redacted = redactSecrets(`session_secret=${value} end`);
  assert.equal(redacted.text, "session_secret=[redacted: secret value] end");
});

test("authorization-style names are checked, author-style names are not", () => {
  const value = gen(32);
  assert.equal(detectSecrets(`authorization_token=${value}`)[0]?.field, "AUTHORIZATION_TOKEN");
  assert.equal(detectSecrets(`certificate_authority_key: ${value}`)[0]?.field, "CERTIFICATE_AUTHORITY_KEY");
  assert.deepEqual(detectSecrets(`author_key=${value}`), []);
  assert.deepEqual(detectSecrets(`co_authors_token: ${value}`), []);
});

test("redaction keeps the text around the secret", () => {
  const value = fixtures["github-pat"].value;
  const redacted = redactSecrets(`Use ${value} for the deploy job.`);
  assert.equal(redacted.text, "Use [redacted: GitHub personal access token] for the deploy job.");
});

test("redaction is stable when run twice", () => {
  for (const ruleId of Object.keys(fixtures)) {
    const once = redactSecrets(inText(ruleId));
    const twice = redactSecrets(once.text);
    assert.equal(twice.findings.length, 0, `${ruleId}: nothing left to find`);
    assert.equal(twice.text, once.text);
  }
});

test("provider token keeps the name it was assigned to", () => {
  const value = fixtures["stripe-access-token"].value;
  const [finding] = detectSecrets(`export PAYMENTS_KEY="${value}"`);
  assert.equal(finding.rule, "stripe-access-token");
  assert.equal(finding.field, "STRIPE_API_KEY");
  assert.equal(finding.assignedName, "PAYMENTS_KEY");
});

test("a provider token inside an assignment is reported once, as the provider", () => {
  const value = fixtures["openai-api-key"].value;
  const findings = detectSecrets(`OPENAI_API_KEY=${value}`);
  assert.equal(findings.length, 1);
  assert.equal(findings[0].rule, "openai-api-key");
});

test("a collapsed .env selection redacts each secret and leaves the rest", () => {
  const first = gen(32);
  const second = gen(40);
  const text = `SERVICE_TOKEN=${first} DB_PASSWORD=${second} PORT=8080 LOG_LEVEL=debug`;

  const redacted = redactSecrets(text);
  assert.deepEqual(redacted.findings.map((finding) => finding.field), ["SERVICE_TOKEN", "DB_PASSWORD"]);
  assert.equal(
    redacted.text,
    "SERVICE_TOKEN=[redacted: secret value] DB_PASSWORD=[redacted: secret value] PORT=8080 LOG_LEVEL=debug"
  );
});

test("assignment names become field names", () => {
  const cases = {
    apiKey: "API_KEY",
    "client-secret": "CLIENT_SECRET",
    "db.password": "DB_PASSWORD",
    AUTH_TOKEN: "AUTH_TOKEN"
  };
  for (const [name, field] of Object.entries(cases)) {
    const [finding] = detectSecrets(`${name} = "${gen(32)}"`);
    assert.equal(finding?.field, field, name);
  }
});

test("low-entropy and documented example values are not flagged", () => {
  const samples = [
    "gh" + "p_" + "x".repeat(36),
    "AK" + "IA" + "IOSFODNN7" + "EXAMPLE",
    "sk_" + "test_" + "a".repeat(24)
  ];
  for (const sample of samples) {
    assert.deepEqual(detectSecrets(`token ${sample} here`), [], sample.slice(0, 8));
  }
});

test("assignments that are not secrets are left alone", () => {
  const random = gen(32);
  const samples = [
    `csrf_token=${random}`,
    `key_id: ${random}`,
    `public_key=${random}`,
    `api_version: 2026-10-01-preview`,
    `token_url = https://auth.example.test/oauth/token`,
    `password: correcthorsebatterystaple`,
    `api_key = "your_api_key_goes_here_12345"`,
    `secret: xxxxxxxxxxxxxxxxxxxxxxxx1234`,
    `API_KEY=changeme1234567890`,
    `access_token=null`,
    `authentication_method: oauth2-pkce-s256`,
    `encryption_key_algorithm: aes256-gcm-hkdf-sha512`,
    `Keywords: javascript2015 es6 modules`,
    `api_host=api2.eu-west-1.example.test`,
    `secret_version: projects/123456789012/secrets/db-password/versions/42`,
    `key_path=/etc/ssl/private/server2.key`,
    `token_count: 12345678901234567890`,
    `auth_handler: getOAuth2TokenV1Handler`,
    `api_controller = getUserProfileV2Controller`,
    `access_policy: allowReadOnlyForTeam42Members`,
    `token_expiry=20261213T104207Z`,
    `key_schedule: rotate-every-90-days-at-0300`,
    `Authorization: Bearer <token>`,
    `Authorization: Bearer your_access_token_12345`,
    `Authorization: Bearer access-token-goes-here`
  ];
  for (const sample of samples) {
    assert.deepEqual(detectSecrets(sample), [], sample);
  }
});

test("ordinary highlights produce no findings", () => {
  const samples = [
    "The key to understanding this access pattern: tokenization happens before the author signs off.",
    "Password requirements: at least 12 characters, one number and one symbol.",
    "See commit " + gen(40, HEX) + " for the fix.",
    "Request id 3f1c2b7e-9a4d-4e8b-b6f1-0d2c5a7e9b13 failed at 2026-12-13T10:42:07Z.",
    "https://docs.example.test/reference?api_version=2026-10-01&page=12345678901234",
    "Secret Service or Linux keyutils via keyring, version 4.0.0-rc.1+build.20261213",
    "Tokens are counted per request; the access tier is set by the account author.",
    "function getApiKey(config) { return config.apiKey || process.env.API_KEY; }",
    "eyebrow-raising results: everything.else.matters in the end"
  ];
  for (const sample of samples) {
    const redacted = redactSecrets(sample);
    assert.equal(redacted.findings.length, 0, sample);
    assert.equal(redacted.text, sample);
  }
});

test("non-string and short input is ignored", () => {
  for (const input of [undefined, null, 42, {}, "", "short"]) {
    assert.deepEqual(detectSecrets(input), []);
  }
});

test("large input finishes quickly", () => {
  const words = [];
  for (let i = 0; i < 40000; i += 1) {
    words.push(i % 7 === 0 ? `key_${gen(6)}=` : gen(5 + (i % 9)));
  }
  const text = `${words.join(" ")} ${gen(200000)}`;

  const started = process.hrtime.bigint();
  detectSecrets(text);
  const elapsedMs = Number(process.hrtime.bigint() - started) / 1e6;
  assert.ok(elapsedMs < 2000, `took ${elapsedMs.toFixed(0)} ms for ${text.length} characters`);
});

test("guardNote returns a clean note untouched", () => {
  const note = { id: "n1", text: "An ordinary highlight about API design.", pageTitle: "Docs", captureType: "browser" };
  const result = guardNote(note);
  assert.equal(result.note, note, "same object");
  assert.equal(result.secretCount, 0);
  assert.equal("secrets" in result.note, false);
});

test("guardNote redacts text and title and types the capture", () => {
  const token = fixtures["github-pat"].value;
  const key = fixtures["gcp-api-key"].value;
  const note = {
    id: "n2",
    text: `GITHUB_TOKEN=${token}`,
    pageTitle: `Settings ${key}`,
    url: "https://example.test/settings",
    captureType: "browser"
  };
  const original = JSON.stringify(note);

  const result = guardNote(note);
  assert.equal(JSON.stringify(note), original, "input note is not mutated");
  assert.equal(result.secretCount, 2);
  assert.equal(result.note.captureType, "secret");
  assert.equal(result.note.text, "GITHUB_TOKEN=[redacted: GitHub personal access token]");
  assert.equal(result.note.pageTitle, "Settings [redacted: Google API key]");
  assert.equal(result.note.url, note.url);
  assert.deepEqual(result.note.secrets, [
    {
      rule: "github-pat",
      kind: "access_token",
      provider: "GitHub",
      label: "GitHub personal access token",
      field: "GITHUB_TOKEN",
      confidence: "high",
      assignedName: "GITHUB_TOKEN",
      foundIn: "text"
    },
    {
      rule: "gcp-api-key",
      kind: "api_key",
      provider: "Google",
      label: "Google API key",
      field: "GOOGLE_API_KEY",
      confidence: "high",
      foundIn: "pageTitle"
    }
  ]);

  const serialized = JSON.stringify(result.note);
  assert.ok(!serialized.includes(token));
  assert.ok(!serialized.includes(key));
});

test("guardNote keeps a non-browser capture type", () => {
  const result = guardNote({ text: `token ${fixtures["npm-access-token"].value}`, captureType: "image" });
  assert.equal(result.note.captureType, "image");
  assert.equal(result.note.secrets.length, 1);
});
