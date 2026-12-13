def rx_fail(n)
  raise ArgumentError, "bad #{n}"
end

def rx_rethrow(n)
  rx_fail(n)
rescue ArgumentError
  puts "wrapping"
  raise
end

rx_rethrow(3)
