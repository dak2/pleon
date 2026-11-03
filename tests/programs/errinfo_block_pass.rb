def run_each(&blk)
  begin
    raise "a"
  rescue
    [1].each(&blk)
  end
end
run_each { |_| e = $!; puts(e.nil? ? "nil" : e.message) }

def run_times(&blk)
  begin
    raise "b"
  rescue
    1.times(&blk)
  end
end
run_times { |_| e = $!; puts(e.nil? ? "nil" : e.message) }

def run_raise(&blk)
  begin
    raise "d"
  rescue
    [1].each(&blk)
  end
end
begin
  run_raise { |_| raise ArgumentError, "inner" }
rescue => e
  c = e.cause
  puts(c.nil? ? "nil" : c.message)
end
