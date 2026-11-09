a = [1, 2, 3]
begin
  raise "boom"
rescue
  puts a[0]
end
