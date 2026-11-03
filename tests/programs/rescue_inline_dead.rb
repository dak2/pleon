def rx_with_log
  yield
ensure
  puts "e"
end

def rx_ret_last
  yield
  return 1
end

begin
  rx_with_log { raise "boom" }
rescue => e
  puts e.message
end

puts rx_ret_last { puts "blk" }
