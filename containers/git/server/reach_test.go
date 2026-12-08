package main

import (
	"encoding/json"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
)

// /reach is the walk a restore runs before it commits a `RestoredTo`: a target held with its whole history but
// reachable from no ref answers nothing missing, a target the disk lacks is missing, a held target whose blob was
// removed reports that blob, and a target the refs already reach walks nothing.

type reachAnswer struct {
	Missing []string `json:"missing"`
	Reached int      `json:"reached"`
}

func reach(t *testing.T, url, body string) reachAnswer {
	t.Helper()
	code, b := postBody(t, url+"/reach?net=7", []byte(body))
	var a reachAnswer
	if err := json.Unmarshal(b, &a); code != 200 || err != nil || a.Missing == nil {
		t.Fatalf("reach: %d %s", code, b)
	}
	return a
}

func TestReachWalksTargetsNotOnRefs(t *testing.T) {
	s := serve(t)
	call(t, s, "POST", "/init?net=7")
	wt := t.TempDir()
	base := history(t, wt, 3, 50, 2)
	run(t, wt, "", "push", "-q", repo("7"), "main")
	run(t, wt, "", "checkout", "-q", "-b", "gone")
	gone := commit(t, wt, map[string]string{"gone.txt": "gone\n"})
	run(t, wt, "", "push", "-q", repo("7"), "gone")
	run(t, repo("7"), "", "update-ref", "-d", "refs/heads/gone")
	run(t, wt, "", "checkout", "-q", "-b", "holed", base)
	holed := commit(t, wt, map[string]string{"holed.txt": "holed\n"})
	blob := run(t, wt, "", "rev-parse", holed+":holed.txt")
	run(t, wt, "", "push", "-q", repo("7"), "holed")
	run(t, repo("7"), "", "update-ref", "-d", "refs/heads/holed")
	if err := os.Remove(filepath.Join(repo("7"), "objects", blob[:2], blob[2:])); err != nil {
		t.Fatalf("remove the loose blob: %v", err)
	}
	absent := strings.Repeat("ab", 20)

	if a := reach(t, s.URL, ""); len(a.Missing) != 0 || a.Reached != 0 {
		t.Fatalf("empty body: %+v", a)
	}
	if a := reach(t, s.URL, base+"\n"); len(a.Missing) != 0 || a.Reached != 0 {
		t.Fatalf("a target main reaches: %+v", a)
	}
	// gone, its tree, and the new blob; the rest of its history is main's.
	if a := reach(t, s.URL, "\n"+gone+"\n\n"); len(a.Missing) != 0 || a.Reached != 3 {
		t.Fatalf("gone: %+v", a)
	}
	if a := reach(t, s.URL, absent+"\n"+gone); !reflect.DeepEqual(a.Missing, []string{absent}) || a.Reached != 3 {
		t.Fatalf("absent and gone: %+v", a)
	}
	want := []string{absent, blob}
	if blob < absent {
		want = []string{blob, absent}
	}
	if a := reach(t, s.URL, holed+"\n"+absent+"\n"+absent+"\n"+gone+"\n"); !reflect.DeepEqual(a.Missing, want) ||
		a.Reached != 5 {
		t.Fatalf("holed, absent twice, and gone: %+v, want missing %v", a, want)
	}
}

func TestReachRefusesABadLine(t *testing.T) {
	s := serve(t)
	call(t, s, "POST", "/init?net=7")
	for _, body := range []string{"xyz\n", strings.Repeat("AB", 20) + "\n", strings.Repeat("ab", 32) + "\n"} {
		if code, b := postBody(t, s.URL+"/reach?net=7", []byte(body)); code != 400 {
			t.Fatalf("%q: %d %s", body, code, b)
		}
	}
	if code, b := postBody(t, s.URL+"/reach?net=8", nil); code != 404 {
		t.Fatalf("no repository: %d %s", code, b)
	}
}
