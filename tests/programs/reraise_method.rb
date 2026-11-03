def rm_again
  raise
end

def rm_wrap
  yield
rescue => e
  puts "wrapped #{e.message}"
end

rm_wrap do
  begin
    raise IndexError, "first"
  rescue
    rm_again
  end
end

begin
  raise "x"
rescue
  [1].each { |_| raise }
end
