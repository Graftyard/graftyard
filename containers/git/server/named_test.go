package main

import (
	"fmt"
	"slices"
	"strings"
	"testing"
)

// `named-refs`: a detail-only validate (a REST ref write) reads only its updates' refs and HEAD. Against the snapshot of
// every ref, on the same repository, each update's fast-forward, merge base and paths are the same; its new commits are
// the design's (reachable from the new tip and from no old tip and not HEAD), so they hold every commit the full
// snapshot found and differ only by commits another ref reaches; and `behind` holds every write the full snapshot held.
func TestNamedSnapshotAnswersAsTheFullOne(t *testing.T) {
	s := serve(t)
	call(t, s, "POST", "/init?net=7")
	rp := repo("7")
	wt := t.TempDir()
	run(t, wt, "", "init", "-q", "-b", "main")
	base := commitMsg(t, wt, map[string]string{"pkg/a.go": "a\n", "README": "r\n"}, "base")
	main := commitMsg(t, wt, map[string]string{"pkg/a.go": "a1\n"}, "main")
	run(t, wt, "", "checkout", "-qb", "feature", base)
	f1 := commitMsg(t, wt, map[string]string{"docs/f.md": "f\n"}, "f1")
	f2 := commitMsg(t, wt, map[string]string{"pkg/b.go": "b\n"}, "f2\n\nGraftyard-Session: https://h/o/r/_graftyard/sessions/s1")
	run(t, wt, "", "checkout", "-qb", "dir/x", main)
	dx := commitMsg(t, wt, map[string]string{"x": "x\n"}, "dx")
	// A commit no ref names, as `POST git/commits` leaves one, on top of main.
	run(t, wt, "", "checkout", "-q", "main")
	loose := commitMsg(t, wt, map[string]string{"pkg/c.go": "c\n"}, "loose")
	run(t, wt, "", "reset", "-q", "--hard", main)
	run(t, wt, "", "push", "-q", rp, "main", "feature", "dir/x", loose+":refs/tmp/loose")
	run(t, rp, "", "update-ref", "-d", "refs/tmp/loose")
	run(t, rp, "", "symbolic-ref", "HEAD", "refs/heads/main")
	// Many other refs, as BF-62's load leaves them: none is read by a named snapshot.
	var many strings.Builder
	for i := range 300 {
		fmt.Fprintf(&many, "create refs/heads/load/b%03d %s\n", i, main)
	}
	run(t, rp, many.String(), "update-ref", "--stdin")
	// A fork's namespace: its HEAD is the fork's main, at f1.
	run(t, rp, "", "update-ref", "refs/namespaces/42/refs/heads/main", f1)
	run(t, rp, "", "symbolic-ref", "refs/namespaces/42/HEAD", "refs/namespaces/42/refs/heads/main")

	z := strings.Repeat("0", 40)
	cases := []struct {
		name    string
		refns   string
		forks   []string
		base    string
		us      []update
		commits []string // the named snapshot's new commits, newest first
	}{
		{"create at HEAD's tip", "", nil, "", []update{{main, z, "refs/heads/n1"}}, nil},
		{"create at a commit no ref names", "", nil, "", []update{{loose, z, "refs/heads/n2"}}, []string{loose}},
		{"fast-forward to a commit no ref names", "", nil, "", []update{{loose, main, "refs/heads/main"}}, []string{loose}},
		{"non-fast-forward", "", nil, "", []update{{f2, dx, "refs/heads/dir/x"}}, []string{f2, f1}},
		{"create at another branch's tip", "", nil, "", []update{{f2, z, "refs/heads/n3"}}, []string{f2, f1}},
		{"a name below which refs sit", "", nil, "", []update{{main, z, "refs/heads/dir"}}, nil},
		{"two updates", "", nil, "", []update{{f1, z, "refs/heads/n4"}, {loose, main, "refs/heads/main"}}, nil},
		{"a fork's write, against its HEAD", "42", nil, "", []update{{f2, f1, "refs/heads/main"}}, []string{f2}},
		// A root view hides the fork's refs (`forks=`), so neither snapshot reads that ref or cuts its tip.
		{"a root write to a fork's ref", "", []string{"42"}, "", []update{{f2, f1, "refs/namespaces/42/refs/heads/main"}}, []string{f2, f1}},
		// A fork-mode agent's write (`basehead`): its merge base is taken with the base's branch, which `details` reads.
		{"a fork-mode write against its base's branch", "42", nil, "refs/heads/feature", []update{{f2, z, "refs/heads/w"}}, []string{f2}},
	}
	env := []string{derivedEnv}
	for _, c := range cases {
		full, err := snapshot("7", rp, c.refns, c.forks, env)
		if err != nil {
			t.Fatal(err)
		}
		named, err := snapshotNamed("7", rp, c.refns, c.forks, c.us, env)
		if err != nil {
			t.Fatal(err)
		}
		if named.refs["HEAD"] != full.refs["HEAD"] {
			t.Fatalf("%s: HEAD %q, full %q", c.name, named.refs["HEAD"], full.refs["HEAD"])
		}
		for _, u := range c.us {
			if named.refs[u.Ref] != full.refs[u.Ref] {
				t.Fatalf("%s: %s is %q, full %q", c.name, u.Ref, named.refs[u.Ref], full.refs[u.Ref])
			}
		}
		for k := range named.refs {
			if k != "HEAD" && !slices.ContainsFunc(c.us, func(u update) bool { return u.Ref == k }) {
				t.Fatalf("%s: the named snapshot read %s", c.name, k)
			}
		}
		if strings.Count(named.not(), "\n") > 3+len(c.us) {
			t.Fatalf("%s: the named snapshot cuts %d tips", c.name, strings.Count(named.not(), "\n")-1)
		}
		dn, err := details(rp, env, named, c.us, c.base)
		if err != nil {
			t.Fatalf("%s: %v", c.name, err)
		}
		df, err := details(rp, env, full, c.us, c.base)
		if err != nil {
			t.Fatalf("%s: %v", c.name, err)
		}
		if len(dn) != len(df) {
			t.Fatalf("%s: %d details, full %d", c.name, len(dn), len(df))
		}
		for i := range dn {
			n, f := dn[i], df[i]
			if n.Ref != f.Ref || n.FF != f.FF || n.MergeBase != f.MergeBase || !slices.Equal(n.Paths, f.Paths) {
				t.Fatalf("%s: %+v, full %+v", c.name, n, f)
			}
			// Every commit the full snapshot reported, and in its order.
			var got, want []string
			for _, x := range n.Commits {
				got = append(got, x.Oid)
			}
			for _, x := range f.Commits {
				want = append(want, x.Oid)
			}
			at := 0
			for _, w := range want {
				for at < len(got) && got[at] != w {
					at++
				}
				if at == len(got) {
					t.Fatalf("%s: commits %v lack the full snapshot's %v", c.name, got, want)
				}
			}
			if len(c.us) == 1 && !slices.Equal(got, c.commits) {
				t.Fatalf("%s: commits %v, want %v", c.name, got, c.commits)
			}
		}
		bn, err := behind(rp, env, named, c.us, nil)
		if err != nil {
			t.Fatal(err)
		}
		bf, err := behind(rp, env, full, c.us, nil)
		if err != nil {
			t.Fatal(err)
		}
		if bf && !bn {
			t.Fatalf("%s: the full snapshot holds the write and the named one does not", c.name)
		}
	}

	// Through /validate: the answers a REST ref write reads (it exists, it is a fast-forward) are the same, and an
	// object the disk lacks is still the write's 422.
	code, o, body := validateDetail(t, s.URL, nil, []update{{dx, f2, "refs/heads/feature"}}, nil)
	if code != 200 || len(o.Detail) != 1 || o.Detail[0].FF {
		t.Fatalf("non-ff write: %d %s", code, body)
	}
	code, o, body = validateDetail(t, s.URL, nil, []update{{loose, main, "refs/heads/main"}}, nil)
	if code != 200 || len(o.Detail) != 1 || !o.Detail[0].FF {
		t.Fatalf("ff write: %d %s", code, body)
	}
	if code, _, body := validateDetail(t, s.URL, nil, []update{{strings.Repeat("e", 40), z, "refs/heads/n5"}}, nil); code != 422 {
		t.Fatalf("a missing object: %d %s", code, body)
	}
}
