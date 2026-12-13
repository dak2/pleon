def rs_divide(a)
  10 / a
ensure
  puts "cleanup"
end

begin
  puts rs_divide(5)
rescue IndexError
  puts "never"
end
puts rs_divide(0)
puts "not reached"
