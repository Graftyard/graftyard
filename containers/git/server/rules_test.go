package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

// M7-WP11's /rules with real keys: CODEOWNERS's last matching line owns a path, and only changed paths' lines are
// answered; a commit is signed only by a key passed for its committer, under GPG, SSH, and S/MIME, and an unsigned
// commit or one signed by another account's key is not. S/MIME (F227) trusts the CA bundle and the install's roots,
// through an intermediate the signature carries, and only a certificate whose subjectAltName is the committer's.

func tool(t *testing.T, name string) {
	if _, err := exec.LookPath(name); err != nil {
		t.Skipf("no %s", name)
	}
}

func sh(t *testing.T, dir string, env []string, stdin string, name string, args ...string) string {
	t.Helper()
	cmd := exec.Command(name, args...)
	cmd.Dir = dir
	cmd.Env = append(os.Environ(), env...)
	cmd.Stdin = strings.NewReader(stdin)
	out, err := cmd.CombinedOutput()
	if err != nil {
		t.Fatalf("%s %v: %v: %s", name, args, err, out)
	}
	return strings.TrimSpace(string(out))
}

func rules(t *testing.T, url string, body rulesReq) rulesOut {
	t.Helper()
	b, _ := json.Marshal(body)
	r, err := http.Post(url+"/rules?net=7", "application/json", bytes.NewReader(b))
	if err != nil {
		t.Fatal(err)
	}
	defer r.Body.Close()
	raw, _ := io.ReadAll(r.Body)
	if r.StatusCode != 200 {
		t.Fatalf("/rules: %d %s", r.StatusCode, raw)
	}
	var o rulesOut
	if err := json.Unmarshal(raw, &o); err != nil {
		t.Fatalf("%v: %s", err, raw)
	}
	return o
}

func TestRules(t *testing.T) {
	tool(t, "gpg")
	tool(t, "ssh-keygen")
	tool(t, "gpgsm")
	tool(t, "openssl")
	s, wt, push := uiRepo(t)
	keys := t.TempDir()
	gnupg := filepath.Join(keys, "gnupg")
	os.MkdirAll(gnupg, 0o700)
	os.WriteFile(filepath.Join(gnupg, "gpgsm.conf"), []byte("disable-crl-checks\n"), 0o600)
	genv := []string{"GNUPGHOME=" + gnupg}
	// A GPG key for mona, an SSH key for devon, an S/MIME certificate for sam, and a GPG key for mallory.
	gpgKey := func(uid string) (string, string) {
		sh(t, keys, genv, "", "gpg", "--batch", "--pinentry-mode", "loopback", "--passphrase", "", "--quick-gen-key", uid,
			"ed25519", "sign", "0")
		fpr := ""
		for _, l := range strings.Split(sh(t, keys, genv, "", "gpg", "--with-colons", "--list-keys", uid), "\n") {
			if f := strings.Split(l, ":"); f[0] == "fpr" && fpr == "" {
				fpr = f[9]
			}
		}
		return fpr, sh(t, keys, genv, "", "gpg", "--armor", "--export", fpr)
	}
	monaFpr, monaPub := gpgKey("Mona <mona@example.com>")
	malFpr, malPub := gpgKey("Mallory <mallory@example.com>")
	sh(t, keys, nil, "", "ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", "devon", "-C", "devon")
	devonPub, _ := os.ReadFile(filepath.Join(keys, "devon.pub"))
	// S/MIME: root A (the install's) -> an intermediate -> sam's leaf, and a leaf naming sam only in its subject; root
	// B in the CA bundle -> a leaf for sam; root C nowhere -> a leaf for sam.
	os.WriteFile(filepath.Join(keys, "x.cnf"), []byte("[ca]\nbasicConstraints=critical,CA:TRUE\n"+
		"keyUsage=critical,keyCertSign,cRLSign\n[sam]\nbasicConstraints=CA:FALSE\nkeyUsage=critical,digitalSignature\n"+
		"extendedKeyUsage=emailProtection\nsubjectAltName=email:sam@example.com\n[other]\nbasicConstraints=CA:FALSE\n"+
		"keyUsage=critical,digitalSignature\nextendedKeyUsage=emailProtection\nsubjectAltName=email:sal@example.com\n[upper]\nbasicConstraints=CA:FALSE\n"+
		"keyUsage=critical,digitalSignature\nextendedKeyUsage=emailProtection\nsubjectAltName=email:SAM@Example.COM\n"), 0o600)
	ossl := func(args ...string) { sh(t, keys, nil, "", "openssl", args...) }
	for _, r := range []string{"rootA", "rootB", "rootC"} {
		ossl("req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes", "-keyout", r+".key",
			"-out", r+".pem", "-days", "30", "-subj", "/CN="+r, "-extensions", "ca", "-config", "x.cnf")
	}
	issue := func(name, by, ext, subj string) {
		ossl("req", "-new", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes", "-keyout", name+".key",
			"-out", name+".csr", "-subj", subj, "-config", "x.cnf")
		ossl("x509", "-req", "-in", name+".csr", "-CA", by+".pem", "-CAkey", by+".key", "-CAcreateserial", "-days", "30",
			"-extfile", "x.cnf", "-extensions", ext, "-out", name+".pem")
	}
	issue("int", "rootA", "ca", "/CN=Intermediate")
	issue("sam", "int", "sam", "/CN=Sam")
	issue("sal", "int", "other", "/CN=Sam/emailAddress=sam@example.com")
	issue("samU", "int", "upper", "/CN=Sam U")
	issue("samB", "rootB", "sam", "/CN=Sam B")
	issue("samC", "rootC", "sam", "/CN=Sam C")
	pemOf := func(n string) string { b, _ := os.ReadFile(filepath.Join(keys, n+".pem")); return string(b) }
	// The container's bundle, as the server reads it, with root B appended: gpgsm rejects some of the system roots
	// (alpine's and Debian's carry P-384 roots self-signed with SHA-256), and that must not fail the import.
	system, _ := os.ReadFile(caBundle)
	bundle := filepath.Join(keys, "bundle.crt")
	os.WriteFile(bundle, append(system, []byte("\n"+pemOf("rootB"))...), 0o644)
	defer func(b string) { caBundle = b }(caBundle)
	caBundle = bundle
	// The signer's home holds each leaf's key and the chain, and trusts every root, so gpgsm signs with any of them.
	smFpr := map[string]string{}
	var signerTrust strings.Builder
	for _, n := range []string{"rootA", "rootB", "rootC", "int"} {
		sh(t, keys, genv, pemOf(n), "gpgsm", "--batch", "--import")
	}
	for _, n := range []string{"rootA", "rootB", "rootC"} {
		f := sh(t, keys, nil, "", "openssl", "x509", "-in", n+".pem", "-noout", "-fingerprint", "-sha1")
		fmt.Fprintf(&signerTrust, "%s S relax\n", strings.ReplaceAll(strings.SplitN(f, "=", 2)[1], ":", ""))
	}
	os.WriteFile(filepath.Join(gnupg, "trustlist.txt"), []byte(signerTrust.String()), 0o600)
	for _, n := range []string{"sam", "sal", "samU", "samB", "samC"} {
		ossl("pkcs12", "-export", "-inkey", n+".key", "-in", n+".pem", "-out", n+".p12", "-passout", "pass:")
		sh(t, keys, genv, "", "gpgsm", "--batch", "--pinentry-mode", "loopback", "--passphrase", "", "--import", n+".p12")
		f := sh(t, keys, nil, "", "openssl", "x509", "-in", n+".pem", "-noout", "-fingerprint", "-sha1")
		smFpr[n] = strings.ReplaceAll(strings.SplitN(f, "=", 2)[1], ":", "")
	}
	samFpr := smFpr["sam"]
	roots := []string{pemOf("rootA")}

	// The base: CODEOWNERS under .github, which wins over a root one.
	base := commitMsg(t, wt, map[string]string{
		".github/CODEOWNERS": "# owners\n* @org/all\n*.go @gophers\n/docs/ @mona @org/docs\n/docs/old/\n",
		"CODEOWNERS":         "* @ignored\n",
		"a.go":               "package a\n",
		"README":             "r\n",
	}, "base")
	// Each commit by its committer, signed as asked.
	commitAs := func(email, format, key string, files map[string]string) string {
		for p, c := range files {
			os.MkdirAll(filepath.Dir(filepath.Join(wt, p)), 0o755)
			os.WriteFile(filepath.Join(wt, p), []byte(c), 0o644)
		}
		run(t, wt, "", "add", "-A")
		args := []string{"-c", "user.name=x", "-c", "user.email=" + email, "-c", "committer.email=" + email}
		if format != "" {
			args = append(args, "-c", "gpg.format="+format, "-c", "user.signingkey="+key)
		}
		args = append(args, "commit", "-q", "-m", "c")
		if format != "" {
			args = append(args, "-S")
		}
		env := append(genv, "GIT_COMMITTER_EMAIL="+email, "GIT_AUTHOR_EMAIL="+email)
		sh(t, wt, env, "", "git", args...)
		return run(t, wt, "", "rev-parse", "HEAD")
	}
	gpgC := commitAs("mona@example.com", "openpgp", monaFpr, map[string]string{"docs/x.md": "x\n"})
	sshC := commitAs("devon@example.com", "ssh", filepath.Join(keys, "devon"), map[string]string{"b.go": "package b\n"})
	smC := commitAs("sam@example.com", "x509", samFpr, map[string]string{"docs/old/y.md": "y\n"})
	push()
	all := map[string]signerKeys{
		"mona@example.com":  {Gpg: []string{monaPub}},
		"devon@example.com": {Ssh: []string{string(devonPub)}},
		"sam@example.com":   {X509: true},
	}

	o := rules(t, s.URL, rulesReq{Base: base, Head: smC, Keys: all, Roots: roots})
	// docs/x.md -> /docs/ (mona, org/docs); b.go -> *.go (gophers); docs/old/y.md -> /docs/old/, which owns nothing.
	got, _ := json.Marshal(o.Owners)
	want := `[{"pattern":"*.go","owners":["@gophers"]},{"pattern":"/docs/","owners":["@mona","@org/docs"]}]`
	if string(got) != want {
		t.Fatalf("owners %s, want %s", got, want)
	}
	if !o.Signed {
		t.Fatalf("GPG, SSH and S/MIME commits by their own keys: unsigned at %s", o.Unsigned)
	}
	// The committers, newest first, which the edge reads keys for when it passed none.
	if got := strings.Join(o.Committers, " "); got != "sam@example.com devon@example.com mona@example.com" {
		t.Fatalf("committers %q", got)
	}
	if o := rules(t, s.URL, rulesReq{Base: base, Head: smC}); o.Signed || o.Unsigned != smC || len(o.Committers) != 3 {
		t.Fatalf("no keys passed: %+v", o)
	}
	// A commit the disk lacks is the shard's catch-up cue.
	b, _ := json.Marshal(rulesReq{Base: base, Head: strings.Repeat("e", 40)})
	if r, err := http.Post(s.URL+"/rules?net=7", "application/json", bytes.NewReader(b)); err != nil {
		t.Fatal(err)
	} else if raw, _ := io.ReadAll(r.Body); r.StatusCode != 404 || !strings.HasPrefix(string(raw), "no commit ") {
		t.Fatalf("absent head: %d %s", r.StatusCode, raw)
	}
	// Each signer's key missing, in turn, leaves its commit unsigned.
	for c, who := range map[string]string{gpgC: "mona@example.com", sshC: "devon@example.com", smC: "sam@example.com"} {
		k := map[string]signerKeys{}
		for e, v := range all {
			if e != who {
				k[e] = v
			}
		}
		if o := rules(t, s.URL, rulesReq{Base: base, Head: smC, Keys: k, Roots: roots}); o.Signed || o.Unsigned != c {
			t.Fatalf("without %s's key: %+v, want unsigned at %s", who, o, c)
		}
	}
	// Mallory's key passed as mona's does not verify mona's commit; nor does mallory signing as mona.
	k := map[string]signerKeys{"mona@example.com": {Gpg: []string{malPub}}}
	if o := rules(t, s.URL, rulesReq{Base: base, Head: gpgC, Keys: k}); o.Signed {
		t.Fatal("another account's key verified mona's commit")
	}
	forged := commitAs("mona@example.com", "openpgp", malFpr, map[string]string{"z": "z\n"})
	unsigned := commitAs("mona@example.com", "", "", map[string]string{"u": "u\n"})
	push()
	if o := rules(t, s.URL, rulesReq{Base: smC, Head: forged, Keys: all}); o.Signed || o.Unsigned != forged {
		t.Fatalf("mallory's signature on mona's commit: %+v", o)
	}
	if o := rules(t, s.URL, rulesReq{Base: forged, Head: unsigned, Keys: all}); o.Signed || o.Unsigned != unsigned {
		t.Fatalf("an unsigned commit: %+v", o)
	}
	// Mallory's signature on a commit as mona, then her own signed commit, with both accounts' keys passed: her key
	// verifies her commit only, never mona's, even once it was read for the newer commit.
	forged2 := commitAs("mona@example.com", "openpgp", malFpr, map[string]string{"m2": "m\n"})
	own := commitAs("mallory@example.com", "openpgp", malFpr, map[string]string{"m": "m\n"})
	push()
	both := map[string]signerKeys{
		"mona@example.com":    {Gpg: []string{monaPub}},
		"mallory@example.com": {Gpg: []string{malPub}},
	}
	if o := rules(t, s.URL, rulesReq{Base: forged2, Head: own, Keys: both}); !o.Signed {
		t.Fatalf("mallory's own commit: %+v", o)
	}
	if o := rules(t, s.URL, rulesReq{Base: unsigned, Head: own, Keys: both}); o.Signed || o.Unsigned != forged2 {
		t.Fatalf("mallory's key on mona's commit, both keys passed: %+v", o)
	}
	// S/MIME, one commit each by sam: which root, which certificate, and whether the edge marked the address.
	sam := map[string]signerKeys{"sam@example.com": {X509: true}}
	prev := own
	for _, c := range []struct {
		name, cert, committer string
		roots                 []string
		keys                  map[string]signerKeys
		signed                bool
	}{
		{"root A not passed", "sam", "sam@example.com", nil, sam, false},
		{"root A as the install's", "sam", "sam@example.com", roots, sam, true},
		{"the address not marked x509", "sam", "sam@example.com", roots, map[string]signerKeys{"sam@example.com": {}}, false},
		{"another account's address marked", "sam", "sam@example.com", roots, map[string]signerKeys{"sal@example.com": {X509: true}}, false},
		{"root B in the CA bundle", "samB", "sam@example.com", nil, sam, true},
		{"root C trusted nowhere", "samC", "sam@example.com", roots, sam, false},
		{"sam only in the subject, sal in the SAN", "sal", "sam@example.com", roots, sam, false},
		{"the SAN in another case", "samU", "sam@example.com", roots, sam, true},
		{"the committer address in another case", "sam", "Sam@Example.COM", roots, sam, true},
	} {
		h := commitAs(c.committer, "x509", smFpr[c.cert], map[string]string{"s/" + c.cert: c.name})
		push()
		if o := rules(t, s.URL, rulesReq{Base: prev, Head: h, Keys: c.keys, Roots: c.roots}); o.Signed != c.signed {
			t.Errorf("%s: signed %v, want %v (%+v)", c.name, o.Signed, c.signed, o)
		}
		prev = h
	}
	// A path only `*` matches is owned by its line.
	if o := rules(t, s.URL, rulesReq{Base: forged, Head: unsigned, Keys: all}); len(o.Owners) != 1 ||
		o.Owners[0].Pattern != "*" {
		t.Fatalf("owners of u: %+v", o.Owners)
	}
}
