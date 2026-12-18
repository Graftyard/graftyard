// oraclebed's front: the install's HTTPS host, as a client sees GHES on port 443. It terminates TLS with the bed's
// local-CA certificate and forwards every request to the install's edge over loopback HTTP, with its Host kept. Every
// REST and GraphQL exchange an oracle makes is appended to -log as one JSON line (method, path, status, request and
// reply bodies when JSON), so `cases.py` can hand each served route to `crates/api/gh/validate.py`. git's bodies
// stream through unrecorded. For LR-4 the target is a hosted edge (`-to https://<host> -dial <ip>:443`), so the
// oracles reach it through the same recording front.
//
//	front -listen 127.0.0.1:443 -cert tls.pem -key tls.key -to http://127.0.0.1:8807 -log exchanges.jsonl
package main

import (
	"bytes"
	"context"
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/http/httputil"
	"net/url"
	"os"
	"strings"
	"sync"
	"time"
)

const maxBody = 8 << 20

// reqBody keys a recorded request's JSON body on its context, for the reply's line.
type reqBody struct{}

type exchange struct {
	Method string          `json:"method"`
	Path   string          `json:"path"`
	Status int             `json:"status"`
	Agent  string          `json:"agent"`
	Req    json.RawMessage `json:"req,omitempty"`
	Reply  json.RawMessage `json:"reply,omitempty"`
	Loc    string          `json:"location,omitempty"`
}

func recorded(p string) bool {
	return strings.HasPrefix(p, "/api/v3/") || p == "/api/v3" || p == "/api/graphql"
}

func asJSON(b []byte) json.RawMessage {
	if len(b) == 0 || !json.Valid(b) {
		return nil
	}
	return json.RawMessage(b)
}

func main() {
	listen := flag.String("listen", "127.0.0.1:443", "address")
	cert := flag.String("cert", "", "certificate chain")
	key := flag.String("key", "", "key")
	to := flag.String("to", "", "the edge's loopback URL")
	logPath := flag.String("log", "", "exchanges, one JSON line each")
	dial := flag.String("dial", "", "the address every upstream connection dials (a hosted edge's IP:443, since /etc/hosts points its name here)")
	flag.Parse()
	target, err := url.Parse(*to)
	if err != nil || target.Host == "" {
		fmt.Fprintln(os.Stderr, "-to must be the edge's URL")
		os.Exit(2)
	}
	out, err := os.OpenFile(*logPath, os.O_APPEND|os.O_WRONLY, 0)
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(2)
	}
	var mu sync.Mutex
	p := httputil.NewSingleHostReverseProxy(target)
	p.FlushInterval = -1
	// Never the environment's proxy: the target is loopback, or a hosted edge reached directly at -dial.
	t := http.DefaultTransport.(*http.Transport).Clone()
	t.Proxy = nil
	if *dial != "" {
		d := &net.Dialer{Timeout: 30 * time.Second}
		t.DialContext = func(ctx context.Context, network, _ string) (net.Conn, error) {
			return d.DialContext(ctx, network, *dial)
		}
	}
	p.Transport = t
	base := p.Director
	p.Director = func(r *http.Request) {
		host := r.Host
		base(r)
		r.Host = host
		// A recorded exchange asks for no encoding of its own, so the transport asks for gzip and hands back plain
		// bytes to record and pass on: Cloudflare compresses what workerd locally does not, and LR-4's first hosted
		// validate read 27 compressed replies as no JSON.
		if recorded(r.URL.Path) {
			r.Header.Del("Accept-Encoding")
		}
		r.Header.Set("X-Forwarded-Proto", "https")
	}
	p.ModifyResponse = func(resp *http.Response) error {
		r := resp.Request
		isJSON := strings.Contains(resp.Header.Get("content-type"), "json")
		if !recorded(r.URL.Path) || !isJSON && resp.StatusCode != 204 && resp.StatusCode != 302 {
			return nil
		}
		body, err := io.ReadAll(io.LimitReader(resp.Body, maxBody))
		if err != nil {
			return err
		}
		resp.Body.Close()
		resp.Body = io.NopCloser(bytes.NewReader(body))
		e := exchange{Method: r.Method, Path: r.URL.RequestURI(), Status: resp.StatusCode, Agent: r.Header.Get("user-agent"),
			Reply: asJSON(body), Loc: resp.Header.Get("location")}
		if b, ok := r.Context().Value(reqBody{}).([]byte); ok {
			e.Req = asJSON(b)
		}
		line, _ := json.Marshal(e)
		mu.Lock()
		out.Write(append(line, '\n'))
		mu.Unlock()
		return nil
	}
	h := http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if recorded(r.URL.Path) && r.Body != nil && strings.Contains(r.Header.Get("content-type"), "json") {
			b, err := io.ReadAll(io.LimitReader(r.Body, maxBody))
			if err == nil {
				r.Body = io.NopCloser(bytes.NewReader(b))
				r = r.WithContext(context.WithValue(r.Context(), reqBody{}, b))
			}
		}
		p.ServeHTTP(w, r)
	})
	fmt.Fprintln(os.Stderr, http.ListenAndServeTLS(*listen, *cert, *key, h))
	os.Exit(1)
}
