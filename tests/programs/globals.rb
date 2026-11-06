def bump
  $count = $count * 2 + 1
end

def peek
  $unset.nil?
end

$count = 0
bump
bump
puts $count
puts peek
$name = "na" + "me"
i = 0
while i < 200000
  t = i.to_s
  i += 1
end
puts $name
$big = 4611686018427387904
puts $big + 1
puts($count = 7)
