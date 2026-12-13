def rm_again
  raise
end

begin
  raise IndexError, "x"
rescue
  rm_again
end
