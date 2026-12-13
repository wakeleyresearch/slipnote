/*
 * Fake credentials for tests.
 *
 * Every value is generated at run time from a fixed seed, so no token-shaped
 * literal is committed (which would trip secret scanners on push) and none of
 * them was ever issued by a provider. Prefixes are split across string
 * concatenations for the same reason.
 */
"use strict";

const UPPER = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const LOWER = "abcdefghijklmnopqrstuvwxyz";
const DIGITS = "0123456789";
const ALNUM = UPPER + LOWER + DIGITS;
const LOWER_ALNUM = LOWER + DIGITS;
const HEX = "0123456789abcdef";
const BASE32 = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

// mulberry32: small, seeded, and even enough for measuring detection rates.
function createGenerator(seed = 20261213) {
  let state = seed >>> 0;
  const next = () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  return (length, charset = ALNUM) => {
    let out = "";
    for (let i = 0; i < length; i += 1) {
      out += charset[Math.floor(next() * charset.length)];
    }
    return out;
  };
}

const gen = createGenerator();

// One fixture per detector rule: the fake value and the destination field the
// detector should suggest. `prefix` is the text a rule needs before the value;
// `tailCharset` is what a longer token of that kind would continue with.
const fixtures = {
  "anthropic-admin-api-key": {
    value: "sk-ant-" + "admin01-" + gen(93) + "AA",
    field: "ANTHROPIC_ADMIN_API_KEY"
  },
  "anthropic-api-key": {
    value: "sk-ant-" + "api03-" + gen(93) + "AA",
    field: "ANTHROPIC_API_KEY"
  },
  "openai-api-key": {
    value: "sk-" + "proj-" + gen(74) + "T3Blbk" + "FJ" + gen(74),
    field: "OPENAI_API_KEY"
  },
  "aws-access-token": {
    // Fixed length: a longer run is not an access key id.
    value: "AK" + "IA" + gen(16, BASE32),
    field: "AWS_ACCESS_KEY_ID",
    fixedLength: true
  },
  "github-pat": {
    value: "gh" + "p_" + gen(36),
    field: "GITHUB_TOKEN"
  },
  "github-fine-grained-pat": {
    value: "github_" + "pat_" + gen(82),
    field: "GITHUB_TOKEN"
  },
  "github-oauth": {
    value: "gh" + "o_" + gen(36),
    field: "GITHUB_OAUTH_TOKEN"
  },
  "github-app-token": {
    value: "gh" + "s_" + gen(36),
    field: "GITHUB_APP_TOKEN"
  },
  "github-refresh-token": {
    value: "gh" + "r_" + gen(36),
    field: "GITHUB_REFRESH_TOKEN"
  },
  "gitlab-pat": {
    value: "gl" + "pat-" + gen(20),
    field: "GITLAB_TOKEN"
  },
  "slack-bot-token": {
    value: "xo" + "xb-" + gen(12, DIGITS) + "-" + gen(12, DIGITS) + "-" + gen(24),
    field: "SLACK_BOT_TOKEN"
  },
  "slack-user-token": {
    value: "xo" + "xp-" + gen(12, DIGITS) + "-" + gen(12, DIGITS) + "-" + gen(12, DIGITS) + "-" + gen(32, LOWER_ALNUM),
    field: "SLACK_USER_TOKEN"
  },
  "slack-app-token": {
    value: "xa" + "pp-1-A" + gen(10, UPPER + DIGITS) + "-" + gen(13, DIGITS) + "-" + gen(64, LOWER_ALNUM),
    field: "SLACK_APP_TOKEN"
  },
  "slack-webhook-url": {
    value: "https://hooks." + "slack.com/services/" + "T" + gen(10, UPPER + DIGITS) + "/B" + gen(10, UPPER + DIGITS) + "/" + gen(24),
    field: "SLACK_WEBHOOK_URL"
  },
  "stripe-access-token": {
    value: "sk_" + "live_" + gen(24),
    field: "STRIPE_API_KEY"
  },
  "gcp-api-key": {
    value: "AI" + "za" + gen(35),
    field: "GOOGLE_API_KEY"
  },
  "npm-access-token": {
    value: "np" + "m_" + gen(36, LOWER_ALNUM),
    field: "NPM_TOKEN",
    tailCharset: LOWER_ALNUM
  },
  "pypi-upload-token": {
    value: "pypi-" + "AgEIcHlwaS5vcmc" + gen(70),
    field: "PYPI_TOKEN"
  },
  "sendgrid-api-token": {
    value: "SG" + "." + gen(22) + "." + gen(43),
    field: "SENDGRID_API_KEY"
  },
  "huggingface-access-token": {
    value: "hf" + "_" + gen(34, UPPER + LOWER),
    field: "HF_TOKEN",
    tailCharset: UPPER + LOWER
  },
  "digitalocean-pat": {
    value: "dop" + "_v1_" + gen(64, HEX),
    field: "DIGITALOCEAN_TOKEN",
    tailCharset: HEX
  },
  "private-key": {
    // As the capture path delivers it: line breaks collapsed to spaces.
    value: [
      "-----BEGIN " + "RSA PRIVATE KEY-----",
      gen(64),
      gen(64),
      gen(40) + "==",
      "-----END " + "RSA PRIVATE KEY-----"
    ].join(" "),
    field: "PRIVATE_KEY",
    fixedLength: true
  },
  "jwt": {
    value: "ey" + "J" + gen(33) + "." + "ey" + "J" + gen(60) + "." + gen(43),
    field: "JWT"
  },
  "http-auth-header": {
    value: gen(40),
    field: "AUTHORIZATION",
    prefix: "Authorization: Bearer "
  },
  "generic-api-key": {
    value: gen(32),
    field: "DB_PASSWORD",
    prefix: "db_password="
  }
};

const BASE64 = ALNUM + "+/";

module.exports = { fixtures, gen, ALNUM, HEX, BASE64 };
