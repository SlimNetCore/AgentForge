import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'

import { PipelineStudio } from './PipelineStudio'
import { SkillsPanel } from './SkillsPanel'

export function StudioView() {
  return (
    <Tabs defaultValue="pipeline" className="h-full min-h-0 gap-0">
      <div className="border-b px-3 py-2">
        <TabsList>
          <TabsTrigger value="pipeline">Pipeline</TabsTrigger>
          <TabsTrigger value="skills">Skills</TabsTrigger>
        </TabsList>
      </div>
      <TabsContent value="pipeline" className="min-h-0">
        <PipelineStudio />
      </TabsContent>
      <TabsContent value="skills" className="min-h-0">
        <SkillsPanel />
      </TabsContent>
    </Tabs>
  )
}
