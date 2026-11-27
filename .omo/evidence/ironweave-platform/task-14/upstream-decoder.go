package main

import (
	"bufio"
	"fmt"
	"go.opentelemetry.io/collector/pdata/ptrace/ptraceotlp"
	"os"
	"strings"
)

func main() {
	in := bufio.NewScanner(os.Stdin)
	n, failed, priced := 0, 0, 0
	for in.Scan() {
		body, found := strings.CutPrefix(in.Text(), "OTLP ")
		if !found {
			continue
		}
		request := ptraceotlp.NewExportRequest()
		if err := request.UnmarshalJSON([]byte(body)); err != nil {
			panic(err)
		}
		if request.Traces().SpanCount() != 1 {
			panic("expected one span in each request")
		}
		span := request.Traces().ResourceSpans().At(0).ScopeSpans().At(0).Spans().At(0)
		if span.TraceID().IsEmpty() || span.SpanID().IsEmpty() {
			panic("invalid trace/span ID")
		}
		run, found := span.Attributes().Get("ironweave.run.id")
		if !found || run.Str() != "child" {
			panic("wrong run")
		}
		if span.Status().Code().String() == "Error" {
			failed++
		}
		if val, found := span.Attributes().Get("ironweave.cost.nanos"); found {
			if val.Int() != 7500 {
				panic("unexpected fixture cost")
			}
			priced++
		}
		fmt.Printf("decoded span=%s trace=%s parent=%s name=%s status=%s\n", span.SpanID(), span.TraceID(), span.ParentSpanID(), span.Name(), span.Status().Code())
		n++
	}
	if err := in.Err(); err != nil {
		panic(err)
	}
	if n != 7 || failed != 3 || priced != 1 {
		panic(fmt.Sprintf("unexpected decoded totals: %d/%d/%d", n, failed, priced))
	}
	fmt.Printf("OpenTelemetry collector pdata decoded %d spans including %d failed and %d priced model\n", n, failed, priced)
}
