// The key for the "Update" button and the signature in newest.txt (app/src/update.rs).
//   node sign.mjs key                    makes the key, once, and prints its public half
//   node sign.mjs sign <folder> [<key>]  writes `zip` and `signature` into newest.txt there
//   node sign.mjs check <folder> [<key>] looks whether they fit the ZIP file
// The key lies in ~/.ssh/conquest_update.pem. It never belongs into a repository, a release or a
// message. Without it no launcher out there takes another update from the button.
import * as crypto from "node:crypto";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";

const [what, folder, other] = process.argv.slice(2);
const place = (what === "key" ? folder : other) ?? path.join(os.homedir(), ".ssh", "conquest_update.pem");
const stop = text => { console.error("STOP: " + text); process.exit(1); };
const half = key => { const { x, y } = crypto.createPublicKey(key).export({ format: "jwk" }); return [x, y].map(n => Buffer.from(n, "base64url").toString("hex").padStart(64, "0")).join(""); };

if (what === "key") {
  if (fs.existsSync(place)) stop(`${place} is there already. Its public half: ${half(fs.readFileSync(place))}`);
  const { privateKey } = crypto.generateKeyPairSync("ec", { namedCurve: "P-256" });
  fs.writeFileSync(place, privateKey.export({ type: "pkcs8", format: "pem" }), { mode: 0o600, flag: "wx" });
  console.log(half(privateKey));
} else if (what === "sign" || what === "check") {
  const news = path.join(folder, "newest.txt");
  const lines = fs.readFileSync(news, "utf8").split(/\r?\n/).filter(l => l.trim());
  const the = k => lines.find(l => l.startsWith(k + " "))?.slice(k.length + 1).trim();
  const version = the("version") ?? stop("no version in newest.txt");
  const zips = fs.readdirSync(folder).filter(f => f.endsWith(".zip"));
  if (zips.length !== 1 || !zips[0].includes(version)) stop(`one ZIP file of version ${version} is needed, there is: ${zips}`);
  const all = fs.readFileSync(path.join(folder, zips[0]));
  const zip = `${zips[0]} ${all.length} ${crypto.createHash("sha256").update(all).digest("hex")}`;
  const text = Buffer.from(`conquest update 1\nversion ${version}\nzip ${zip}\n`);
  const key = fs.readFileSync(place);
  const how = { dsaEncoding: "ieee-p1363" };
  if (what === "sign") {
    const signature = crypto.sign("sha256", text, { key, ...how }).toString("hex");
    const kept = lines.filter(l => !/^(zip|signature) /.test(l));
    fs.writeFileSync(news, [...kept, `zip ${zip}`, `signature ${signature}`].join("\n") + "\n");
    console.log(`signed: ${zip}`);
  } else {
    if (the("zip") !== zip) stop("newest.txt names another ZIP file");
    if (!crypto.verify("sha256", text, { key: crypto.createPublicKey(key), ...how }, Buffer.from(the("signature") ?? "", "hex"))) stop("the signature is wrong");
    console.log(`good: ${zip}`);
  }
} else stop("key, sign or check?");
