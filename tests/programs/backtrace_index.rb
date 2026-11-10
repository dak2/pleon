def bi_fail
  raise ArgumentError, "bad"
end

begin
  bi_fail
rescue => e
  puts e.backtrace[0]
  bt = e.backtrace
  puts bt[1]
  e.backtrace.each { |l| puts l.size > 0 }
end
