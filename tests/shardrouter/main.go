// shardrouter gives each shard object of a local bed its own `shard-server` and disk, as each object has its own
// container hosted. A site script's `SHARD_URL` of `http://127.0.0.1:<port>/o/{object}` sends every container call of
// object N to `/o/<N>/<path>` here (`graftyard_git::host::shard_url`); the first call for an object starts
// `shard-server` with `GRAFT_DATA=<root>/<n>` on a free loopback port, and the call and every later one go to it.
// One `shard-server` for all of a site's objects let a pool shard's rehydrate wipe the repository the network's first
// shard was validating against (`decisions/OPEN-QUESTIONS.md`, F285).
//
//	shardrouter -listen 127.0.0.1:8840 -root <dir> -server <shard-server>
package main

import (
	"crypto/sha256"
	"encoding/hex"
	"flag"
	"fmt"
	"net"
	"net/http"
	"net/http/httputil"
	"net/url"
	"os"
	"os/exec"
	"os/signal"
	"path/filepath"
	"strings"
	"sync"
	"syscall"
	"time"
)

var (
	root   = flag.String("root", "", "directory holding each object's data directory")
	server = flag.String("server", "", "the shard-server binary")
	mu     sync.Mutex
	routes = map[string]*httputil.ReverseProxy{}
	procs  []*exec.Cmd
)

func freePort() (string, error) {
	l, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		return "", err
	}
	defer l.Close()
	return l.Addr().String(), nil
}

// proxy starts the object's shard-server once and answers its proxy. The directory is a digest of the name, which
// holds `#` and `:`, and the log beside it names the object.
func proxy(object string) (*httputil.ReverseProxy, error) {
	mu.Lock()
	defer mu.Unlock()
	if p, ok := routes[object]; ok {
		return p, nil
	}
	sum := sha256.Sum256([]byte(object))
	dir := filepath.Join(*root, hex.EncodeToString(sum[:8]))
	os.MkdirAll(dir, 0o755)
	os.WriteFile(dir+".name", []byte(object+"\n"), 0o644)
	addr, err := freePort()
	if err != nil {
		return nil, err
	}
	log, err := os.Create(dir + ".log")
	if err != nil {
		return nil, err
	}
	cmd := exec.Command(*server)
	cmd.Env = append(os.Environ(), "GRAFT_DATA="+dir, "GRAFT_LISTEN="+addr)
	cmd.Stdout, cmd.Stderr = log, log
	if err := cmd.Start(); err != nil {
		return nil, err
	}
	procs = append(procs, cmd)
	for i := 0; ; i++ {
		if r, err := http.Get("http://" + addr + "/health"); err == nil {
			r.Body.Close()
			break
		}
		if i == 100 {
			return nil, fmt.Errorf("shard-server for %s did not answer on %s", object, addr)
		}
		time.Sleep(50 * time.Millisecond)
	}
	p := httputil.NewSingleHostReverseProxy(&url.URL{Scheme: "http", Host: addr})
	p.FlushInterval = -1
	routes[object] = p
	return p, nil
}

func main() {
	listen := flag.String("listen", "127.0.0.1:8840", "address to listen on")
	flag.Parse()
	if *root == "" || *server == "" {
		fmt.Fprintln(os.Stderr, "usage: shardrouter -listen <addr> -root <dir> -server <shard-server>")
		os.Exit(2)
	}
	h := http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		rest, ok := strings.CutPrefix(r.URL.Path, "/o/")
		object, path, _ := strings.Cut(rest, "/")
		if !ok || object == "" {
			http.Error(w, "want /o/<object>/<path>", 404)
			return
		}
		object, err := url.PathUnescape(object)
		if err != nil {
			http.Error(w, "bad object", 400)
			return
		}
		p, err := proxy(object)
		if err != nil {
			http.Error(w, err.Error(), 502)
			return
		}
		r.URL.Path, r.URL.RawPath = "/"+path, ""
		p.ServeHTTP(w, r)
	})
	// A bed stops the router with SIGTERM; its shard-servers stop with it.
	stop := make(chan os.Signal, 1)
	signal.Notify(stop, syscall.SIGTERM, syscall.SIGINT)
	srv := &http.Server{Addr: *listen, Handler: h}
	go func() { <-stop; srv.Close() }()
	err := srv.ListenAndServe()
	mu.Lock()
	for _, c := range procs {
		c.Process.Kill()
	}
	mu.Unlock()
	fmt.Fprintln(os.Stderr, err)
	os.Exit(1)
}
