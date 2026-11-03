begin
  raise "x"
rescue
  [1].each { |i| raise }
end
